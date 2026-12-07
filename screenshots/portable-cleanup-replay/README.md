# Portable Cleanup from File

Open the synthetic `Portable Review.zip`, open File with Alt+F, and activate
**Portable Cleanup** with the keyboard. The review lists two verified
removals and one file to keep. Press Escape and verify that the archive regains
keyboard focus and still contains the original rows. Reopen the review and
choose **Stage Removals**. The `__MACOSX` folder disappears, while `notes.txt`
and an ordinary file named `.DS_Store` stay visible. Ctrl+Z restores the removed
folder. All completed replays compare the source ZIP byte for byte.

## Package and fixture

The checks use clean packages from main
`77c4f90f68252c473c5475193300f390337344fa`. The two workflows verify each package checksum and its BUILD-INFO source and
target before launch. The drivers create a disposable profile and a four-entry
fixture with a text file, the unverified `.DS_Store`, the `__MACOSX` directory,
and the AppleDouble resource fork inside it. Removing the resource fork makes
the directory empty and eligible for cleanup.
[Package run](https://github.com/stokaro/arcforge/actions/runs/47843362081)

| Desktop | Coverage | Original frame |
| --- | --- | --- |
| Windows Server 2025 x64 build 26100 and Windows 11 ARM64 build 26200 | 96 DPI, Light, 900 × 660 client pixels. Win32 keyboard input and UI Automation on an isolated native desktop restored after the replay | [File menu](01-windows-file-menu.png), [owned Task Dialog](02-windows-review.png) |
| GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04 ARM64 | 200%, Light and Dark. XTEST sent keys and clicks to nested Wayland. The 3000 × 1940 frame includes the real desktop and owned GTK review | [Light review](03-gnome-review.png) |
| Plasma and KWin 6.6.7 on Ubuntu 26.04 x64 | 100%, Light and Dark. XTEST sent keys and clicks to nested Wayland. The 1600 × 1000 frame includes the real desktop and owned GTK fallback | [Dark review](04-plasma-review.png) |

All six combinations passed menu activation, cancellation and focus recovery,
staging, and Undo. An earlier Plasma Dark replay stopped when the edited title
acquired an asterisk. The passing Wayland run tracks keyboard focus by surface
ID across title changes and reads the review independently of the surrounding
archive. [Windows replays](https://github.com/stokaro/arcforge/actions/runs/47877490493) ·
[GNOME light frame](https://github.com/stokaro/arcforge/actions/runs/47877491314/job/146833007687) ·
[Passing Wayland run](https://github.com/stokaro/arcforge/actions/runs/47878378697)

[Windows driver](https://github.com/stokaro/arcforge/blob/d32b5069e64b0f17b0b219e403280f156a8b9df7/scripts/check_windows_portable_cleanup.ps1) ·
[Wayland driver and fixture](https://github.com/stokaro/arcforge/blob/92470c7deb039dc846cbd92f6a2609e26c6ae4eb/scripts/probe_wayland_portable_cleanup.py) ·
[ZIP cleanup and source validation](../../docs/zip-browser.md#portable-cleanup)
