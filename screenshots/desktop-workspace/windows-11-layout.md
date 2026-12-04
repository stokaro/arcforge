# Workspace layout on Windows 11 ARM64

These are original composed frames of ArcForge on Windows 11 build 26200. The replay verifies the checksum and clean-source manifest for the ARM64 bundle built from `0adc1ee12e8ae55ed121ffc1012001b15a324184`, the same source revision as the GNOME and Plasma layout replay. The packaged executable uses the normal Glow renderer with the pinned software OpenGL driver on the hosted desktop. [Development bundle](https://github.com/stokaro/arcforge/actions/runs/47330331935/artifacts/15839881819) · [Original frames and runner logs](https://github.com/stokaro/arcforge/actions/runs/47337942090/artifacts/15842805433) · [Wayland replay](wayland-layout.md)

| Appearance | Normal window | Compact window |
| --- | --- | --- |
| Light | [Empty](windows-11-layout/light-1280-empty/01-empty-workspace.png) · [Image and properties](windows-11-layout/light-1280-archive/02-image-inspector.png) | [Empty](windows-11-layout/light-900-empty/01-empty-workspace.png) · [Image and properties](windows-11-layout/light-900-archive/02-image-inspector.png) · [Trailing columns](windows-11-layout/light-900-archive/03-trailing-column.png) |
| Dark | [Empty](windows-11-layout/dark-1280-empty/01-empty-workspace.png) · [Image and properties](windows-11-layout/dark-1280-archive/02-image-inspector.png) | [Empty](windows-11-layout/dark-900-empty/01-empty-workspace.png) · [Image and properties](windows-11-layout/dark-900-archive/02-image-inspector.png) · [Trailing columns](windows-11-layout/dark-900-archive/03-trailing-column.png) |

Both appearances were tested at 96 DPI. The requested window sizes were 1280 × 780 and 900 × 660. The captured DWM frames measure 1266 × 773 and 886 × 653 and include the title, menu, and window buttons. The disposable display switched from 1024 × 768 to 1920 × 1080. The replay restored both the original display mode and the original input desktop. [Replay results](windows-11-layout/replay.json) · [Display report](windows-11-layout/display.json)

## What the replay checks

- On startup, the caption, command strip, Files, and Inspector fit at both widths. Open archive and New Archive are visible.
- At normal width, all five default Outline columns are visible. In the compact window the name can abbreviate. Horizontal wheel input reveals the trailing metadata through Ratio while the file remains selected and its image stays open.
- The Inspector retains the order of PNG preview, file properties, and collapsed **Filename and archive metadata** in both themes. The status shows 7,782 bytes and a verified CRC32. The fixture is byte-identical after replay.

The eight startup and open-archive scenes and both trailing-column checks passed. Command overflow and display scales other than 96 DPI remain to be tested. [Layout tracking issue #475](https://github.com/stokaro/arcforge/issues/475) · [Platform presentation tracking issue #476](https://github.com/stokaro/arcforge/issues/476)

## Replay

1. Generate `workspace-demo.zip` with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`. Its SHA-256 is `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.
2. With a fresh portable settings directory, launch the packaged GUI with no archive. Set the appearance, a window size of 1280 × 780 or 900 × 660, and pane widths of 220 for Files and 360 for Inspector. Wait for the startup controls.
3. Relaunch with the fixture. From an empty selection in Outline, press Down three times, Right to expand Photos, and Down to select `Color-study.png`. Wait for the image and verified CRC32.
4. At 900 points, move the pointer inside the Outline and send horizontal wheel input to the right. Wait for Ratio in the header and check that the same PNG remains in the Inspector.
5. Capture the foreground ArcForge window with `Graphics.CopyFromScreen` over the bounds from DWM. Repeat in dark appearance. [Windows replay script](https://github.com/stokaro/arcforge/blob/3251a42c70f75f85e62942deb203259ce04f7f10/scripts/probe_windows_workspace_475.ps1)
