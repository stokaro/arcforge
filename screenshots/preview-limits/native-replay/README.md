# Preview size limits and fourth-page PDF scrolling

These replays use clean product source
`3798bda8987aff1ca40306a8814a8b8462842e4d`. ArcForge opens the fixture through
its regular archive worker. The original, unaltered desktop PNGs show native
window chrome. The replays leave the source ZIP byte-identical.

Generate the [synthetic ZIP](make-fixture.py) with
`python3 make-fixture.py "Preview Limits.zip"`.

1. Select **At 25 MiB.txt**. The preview loads automatically and reports
   CRC32 verification of 26,214,400 bytes.
2. Select **Over 25 MiB.txt**. **Load Full Preview** appears at 26,214,401
   bytes. Activate it and wait for CRC32 verification of the full entry.
3. Open detached Preview. Select and copy the whole text with the platform
   shortcuts. Compare the clipboard against all 26,214,401 bytes independently
   read from the ZIP, including the final UTF-8 line. Press Escape and verify
   that focus returns to the original archive with its selection.
4. Select **Preview pages.pdf** and scroll from the first to the fourth
   rendered page in the Inspector. Repeat in detached Preview. The probes
   sample the purple page marker in the viewport being tested. The detached
   capture excludes a fourth page painted in the Inspector behind it.
5. Select **Too large.bin**, one byte above 64 MiB. Verify the explanation and
   the absence of the opt-in button.

## macOS 26.7.2 ARM64

The checksum-verified [main development bundle](https://github.com/stokaro/arcforge/actions/runs/47575587513)
ran on a hosted 1600 × 1200 display at 1× in light appearance. The composed
workspace is 1280 × 800 points and detached PDF Preview is 780 × 572. The
[Quartz and AppKit replay](https://github.com/stokaro/arcforge/blob/8662906ebc507c0b37e3456465ff2f0e5c8153c6/scripts/check_macos_preview_limits.swift)
locates controls with Accessibility and clicks the native Inspector Preview
button. It posts scroll events over the rendered PDF in each window.

| State | Original frame |
| --- | --- |
| Automatic preview at 25 MiB | [CRC32 verified](macos-arm64/01-automatic-preview.png) |
| One byte over the automatic threshold | [Load Full Preview](macos-arm64/02-load-full-preview.png) |
| Explicitly loaded full text | [CRC32 verified](macos-arm64/03-verified-full-preview.png) |
| Fourth page in Inspector | [Composed workspace](macos-arm64/05-inspector-pdf-fourth.png) |
| Fourth page in detached Preview | [Composed child window](macos-arm64/07-detached-pdf-fourth.png) |
| One byte over the explicit limit | [Preview unavailable](macos-arm64/08-preview-unavailable.png) |

[Measured report](macos-arm64/replay.json) ·
[Original native replay](https://github.com/stokaro/arcforge/actions/runs/47581616360/artifacts/15958098842)

The sampled workspace shows the native toolbar and sidebar background, the
selected archive row, and the Preview above the Inspector properties. The
metadata section remains collapsed. At the end of the detached scroll the
top of the last sheet is above the viewport while the body and the bottom
of that page remain visible.

## KDE Plasma 6.6.7 Wayland x64

The native application built from the same source ran with KWin and Breeze
on Ubuntu 26.04.1. The workspace requested a 900 × 660 logical-point client
on a 1440 × 900 Wayland output at 1×. The originals capture the composed
desktop on its 1600 × 1000 outer X11 display in light appearance. KWin
reports server-side decoration for both the archive workspace and detached
Preview.

The replay invokes **Load Full Preview** and **Open Preview Window** through
AT-SPI. The outer pointer sends wheel steps into the preview viewport. The
Wayland trace confirms their delivery to ArcForge. The first-page and
fourth-page markers are tested inside the detached window's rendered width.
The archive is byte-identical after the application exits.
[Replay source](https://github.com/stokaro/arcforge/blob/dd87584b5e8066005eadc5b6e8215e67447efcbd/scripts/check_wayland_preview_limits.py)

| State | Original frame |
| --- | --- |
| Automatic preview at 25 MiB | [CRC32 verified](plasma-x64/01-automatic-preview.png) |
| One byte over the automatic threshold | [Load Full Preview](plasma-x64/02-load-full-preview.png) |
| Explicitly loaded full text | [CRC32 verified](plasma-x64/03-verified-full-preview.png) |
| Fourth page in Inspector | [Composed workspace](plasma-x64/05-inspector-pdf-fourth.png) |
| Fourth page in detached Preview | [Composed child window](plasma-x64/07-detached-pdf-fourth.png) |
| One byte over the explicit limit | [Preview unavailable](plasma-x64/08-preview-unavailable.png) |

[Measured report](plasma-x64/replay.json) · [Package versions](plasma-x64/versions.txt) ·
[Original native replay](https://github.com/stokaro/arcforge/actions/runs/47582368723/artifacts/15958534495)

The native caption and command strip stay visible above the workspace. The
Inspector keeps the preview, properties, and collapsed metadata in order.
The selection and file names stay legible in the narrow table. Additional
columns extend beyond its right edge.

## Windows 11 ARM64 and Windows Server 2025 x64

The checksum-verified [main development bundles](https://github.com/stokaro/arcforge/actions/runs/47575587513)
ran on isolated Win32 input desktops. Windows 11 build 26200 and Windows
Server 2025 build 26100 used 96 DPI, light appearance, and the pinned
software OpenGL driver. The 900 × 620 workspace client produced a 902 × 621
DWM capture. The detached PDF client measures 780 × 540 and its composed
window measures 782 × 572.

The observer recorded the Inspector action and Load Full Preview as enabled
and visible through UI Automation. A real click activated each button. The
wheel advanced each PDF viewport independently. After the text selection was
visible, Ctrl+C copied the
full detached Text payload, with Windows clipboard line endings normalized
before the UTF-8 byte comparison. The observer waited for the clipboard
sequence to advance before reading it. Escape restored the original workspace and
selection. Both runners restored their previous input desktops after exit.
[Replay source](https://github.com/stokaro/arcforge/blob/a2cd659b1c2d244193a27ba01a2c7eb8a88fabe6/scripts/check_windows_preview_limits.ps1)

| State | Windows 11 ARM64 | Windows Server 2025 x64 |
| --- | --- | --- |
| Automatic preview at 25 MiB | [CRC32 verified](windows-arm64/01-automatic-preview.png) | [CRC32 verified](windows-x64/01-automatic-preview.png) |
| One byte over the automatic threshold | [Load Full Preview](windows-arm64/02-load-full-preview.png) | [Load Full Preview](windows-x64/02-load-full-preview.png) |
| Explicitly loaded full text | [CRC32 verified](windows-arm64/03-verified-full-preview.png) | [CRC32 verified](windows-x64/03-verified-full-preview.png) |
| Fourth page in Inspector | [Composed workspace](windows-arm64/05-inspector-pdf-fourth.png) | [Composed workspace](windows-x64/05-inspector-pdf-fourth.png) |
| Fourth page in detached Preview | [Composed child window](windows-arm64/07-detached-pdf-fourth.png) | [Composed child window](windows-x64/07-detached-pdf-fourth.png) |
| One byte over the explicit limit | [Preview unavailable](windows-arm64/08-preview-unavailable.png) | [Preview unavailable](windows-x64/08-preview-unavailable.png) |

[ARM64 report](windows-arm64/replay.json) · [x64 report](windows-x64/replay.json) ·
[ARM64 original replay](https://github.com/stokaro/arcforge/actions/runs/47583317970/artifacts/15959566511) ·
[x64 original replay](https://github.com/stokaro/arcforge/actions/runs/47583317970/artifacts/15959142497)

The native caption and menu are legible above the toolbar. The Inspector
keeps the active preview above the file properties and collapsed metadata.
The table scrolls horizontally to reveal the trailing columns at this width.

## GNOME Shell 46 Wayland ARM64

The native application built from the same source ran under Mutter 46.2 on
Ubuntu 24.04.5. The 900 × 660 requested workspace is on a 1440 × 900 logical
Wayland output at 1×. The originals show the 1600 × 1000 outer desktop in
light appearance with native window captions. The observer copies the full
large Text payload, then uses a pointer drag on each PDF scrollbar. The
Wayland trace confirms primary-button and motion input in each viewport.
The detached picture shows the purple fourth page in the front window
while the independently scrolled Inspector is still visible behind it.
[Replay source](https://github.com/stokaro/arcforge/blob/293c69b385ebcaf9ed2bd5465fbdd7699c92adbb/scripts/check_wayland_preview_limits.py)

| State | Original frame |
| --- | --- |
| Automatic preview at 25 MiB | [CRC32 verified](gnome-arm64/01-automatic-preview.png) |
| One byte over the automatic threshold | [Load Full Preview](gnome-arm64/02-load-full-preview.png) |
| Explicitly loaded full text | [CRC32 verified](gnome-arm64/03-verified-full-preview.png) |
| Fourth page in Inspector | [Composed workspace](gnome-arm64/05-inspector-pdf-fourth.png) |
| Fourth page in detached Preview | [Composed child window](gnome-arm64/07-detached-pdf-fourth.png) |
| One byte over the explicit limit | [Preview unavailable](gnome-arm64/08-preview-unavailable.png) |

Escape restored the original workspace and PDF selection. The replay then
clicked the over-limit archive row and verified the refusal. The source
remains byte-identical.
[Measured report](gnome-arm64/replay.json) · [Package versions](gnome-arm64/versions.txt) ·
[Original native replay](https://github.com/stokaro/arcforge/actions/runs/47583295709/artifacts/15958947908)

The labels, selection, and preview remain legible in the narrow workspace.
The PDF properties and collapsed metadata stay below the Inspector viewport.
