# Archive list icon size

View > Large list icons enlarges icons and rows in the archive table. The
selection survives toggling the setting in either direction. The fixture ZIP
stayed byte-identical in each passing replay.

| Desktop and appearance | Display scale | Standard | Large | Row pitch, standard → large → restored |
| --- | --- | --- | --- | --- |
| macOS 26.7.2 ARM64, dark | 1× | [Workspace](macos-26-arm64/dark-standard.png) | [Workspace](macos-26-arm64/dark-large.png) | 19.9 → 35.8 → 19.9 pt |
| Windows 11 ARM64, light | 125% | [Workspace](windows-11-arm64/light-standard.png) | [Workspace](windows-11-arm64/light-large.png) | 24 → 36 → 24 DIP |
| Windows Server 2025 x64, dark | 125% | [Workspace](windows-server-2025-x64/dark-standard.png) | [Workspace](windows-server-2025-x64/dark-large.png) | 24 → 36 → 24 DIP |
| GNOME Shell 46.0 Wayland ARM64, light | 200% | [Workspace](gnome-shell-46-arm64/light-standard.png) | [Workspace](gnome-shell-46-arm64/light-large.png) | 28 → 36 → 28 logical px |
| Plasma and KWin 6.6.7 Wayland x64, dark | 100% | [Workspace](plasma-6.6-x64/dark-standard.png) | [Workspace](plasma-6.6-x64/dark-large.png) | 28 → 36 → 28 logical px |

The native captures include the window controls. The Linux captures also
include the surrounding nested desktop. All images are original frames. The
[replay records](replays.json) cover every passing appearance and include
digests for the frames in this directory.

The [build run](https://github.com/stokaro/arcforge/actions/runs/47843362081)
produced the exact packages from `77c4f90f68252c473c5475193300f390337344fa`.
The [Windows replay](https://github.com/stokaro/arcforge/actions/runs/47850317020)
used Alt+V and a pointer click in the owned Win32 View popup. Both appearances
passed on both architectures at 120 DPI in a 900 × 620 DIP client area.
`Top.txt` stayed selected and its CRC32-verified preview remained visible.
The original resolution and scale were restored after the replay.

The [Wayland replay](https://github.com/stokaro/arcforge/actions/runs/47851595371)
used Ctrl+A, Alt+V, and arrow keys to reach the command on Ubuntu 24.04.5 ARM64
with GNOME and Ubuntu 26.04.1 x64 with Plasma. All three entries stayed
selected at each toggle in both appearances. Relaunch restored the large
setting and row pitch. The column header height remained 27 logical pixels.

The [macOS replay](https://github.com/stokaro/arcforge/actions/runs/47850967229)
used the AppKit View menu in a 900 × 660 point window. The dark case opened
detached Preview for the selected `Maple.txt` after enlarging the rows and
returned focus on Escape. In light appearance, the observer included part of
a file icon in the OCR result for `Quartz.txt`. The light case and a physical
Retina run remain unverified in this gallery.
