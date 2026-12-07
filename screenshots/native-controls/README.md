# Appearance, checksum, and command catalog controls

## macOS 26 ARM64

In light appearance, open a ZIP and choose View > Appearance. AppKit
exposes System, Light, and Dark and marks Light. In Settings, choose
Command Availability. Its AppKit sheet belongs to the Settings window.
Done dismisses the sheet. The original ZIP remains unchanged.

| State | Original capture |
| --- | --- |
| AppKit Appearance submenu and the upper workspace | [1600 × 660 desktop region](macos/01-appearance-submenu.png) |
| AppKit Command Availability sheet and its Settings owner | [572 × 468 desktop region](macos/02-command-availability-sheet.png) |

The macOS 26.7.2 (25G332) hosted desktop ran at 1×. Both captures are
original display regions. The replay built application source `fd43991e`
with the pinned Rust toolchain and opened a synthetic `FilesDemo.zip`.
[Replay report](macos/replay.json) ·
[Workflow and fixture](https://github.com/stokaro/arcforge/blob/b2bc07611feddce96ba44560f42b64b794cee8ba/.github/workflows/macos-166-control-evidence.yml) ·
[Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47826826758)

## Linux Openbox X11

Open the synthetic `checksum-demo.zip`. Alt+V opens View. Move to
Appearance to see Follow System Style, Light, and Dark. Select
`Checksum.txt`, open Info, then open the algorithm picker to see CRC32
and SHA-256. Alt+H opens Help, where Command availability opens the
workspace catalog. The original ZIP remains unchanged.

| State | Original capture |
| --- | --- |
| Appearance submenu with Light selected | [Openbox workspace](linux-openbox/01-appearance-submenu.png) |
| Checksum algorithm popup with CRC32 selected | [Openbox workspace](linux-openbox/02-checksum-algorithm-popup.png) |
| Command availability catalog, with the remaining rows clipped below Hash | [Openbox workspace](linux-openbox/03-command-availability.png) |

The Ubuntu 24.04 x64 X11 replay built `fd43991e` with the pinned Rust
toolchain. The original 1282 × 825 pixel frames include the Openbox
caption around a 1280 × 800 client at 96 DPI, in light appearance. The
submenus and catalog body use the workspace renderer.
[Replay report](linux-openbox/replay.json) ·
[Workflow and fixture](https://github.com/stokaro/arcforge/blob/383d26d044a488a20e559ae3f2e170c4ab97d927/.github/workflows/linux-166-control-evidence.yml) ·
[Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47827443069)
