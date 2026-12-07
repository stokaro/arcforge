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

## Windows 11 x64

Open the synthetic `WindowsMenuReplay.zip` and choose View > Appearance.
The Win32 submenu contains Use system setting, Light, and Dark and marks
Light. The popup and submenu belong to the ArcForge process. The archive
remains unchanged after Escape.

| State | Original capture |
| --- | --- |
| Win32 View popup opened from the integrated title bar | [260 × 429 menu window](windows/02-view.png) |
| Win32 Appearance submenu | [196 × 72 menu window](windows/03-appearance-submenu.png) |

Windows build 26100 ran at 96 DPI in light appearance. The hosted replay
built application source `fd43991e`. The integrated title bar uses Win32
popups, and its visible menu headings are rendered by ArcForge. The same
workflow separately verifies the standard top-level Win32 menu adapter.
[Replay report](windows/replay.json) ·
[Workflow and fixture](https://github.com/stokaro/arcforge/blob/8fdd3d01c815d1cd00cb41c2b455d723ac05219a/.github/workflows/windows-166-menu-host.yml) ·
[Hosted comparison](https://github.com/stokaro/arcforge/actions/runs/47830363469)

## Linux Openbox X11

Open the synthetic `checksum-demo.zip`. Alt+V opens View. Move to
Appearance to see Follow System Style, Light, and Dark. Select
`Checksum.txt`, open Info, then open the algorithm picker to see CRC32
and SHA-256. Alt+H opens Help, where Command availability opens the
workspace catalog. The mouse wheel reaches the final `hash` row. Escape
closes the catalog and leaves `Checksum.txt` selected. The ZIP bytes stay
unchanged.

| State | Original capture |
| --- | --- |
| Appearance submenu with Light selected | [Openbox workspace](linux-openbox/01-appearance-submenu.png) |
| Checksum algorithm popup with CRC32 selected | [Openbox workspace](linux-openbox/02-checksum-algorithm-popup.png) |
| Command availability catalog at the top | [Openbox workspace](linux-openbox/03-command-availability.png) |
| Final command visible after wheel scrolling | [Openbox workspace](linux-openbox/04-command-availability-scrolled.png) |
| Original file still selected after Escape | [Openbox workspace](linux-openbox/05-command-availability-dismissed.png) |

All original frames are 1282 × 825 pixels and include the Openbox caption
around a 1280 × 800 client at 96 DPI, in light appearance. The submenus and
catalog body use the workspace renderer. The Appearance and checksum frames
use application source `fd43991e`. The command catalog frames use `02850fe2`
with the scrolling fix. Both replays used Ubuntu 24.04 x64, X11, and the
pinned Rust toolchain.
[Menu replay](https://github.com/stokaro/arcforge/actions/runs/47827443069) ·
[Catalog replay](https://github.com/stokaro/arcforge/actions/runs/47833654439) ·
[Catalog report](linux-openbox/catalog-replay.json) ·
[Workflow and fixture](https://github.com/stokaro/arcforge/blob/50eba2187d7966941d5384ed3971af87ac34b0ef/.github/workflows/linux-166-control-evidence.yml)
