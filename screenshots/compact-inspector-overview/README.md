# Archive overview in the compact Inspector

The File tab shows the archive overview when no row is selected. At high app
zoom its title wraps between whole words. Select All on a one-file ZIP moves
the Inspector to the file and loads its verified preview. Returning to the
default zoom preserves the selected row and preview.

| Scene | macOS | Windows 11 | GNOME Wayland |
| --- | --- | --- | --- |
| Archive opened, no file selected, at normal zoom | [Light](macos/light/01-overview.png) | [Light](windows/light/01-overview.png) | [Light](gnome/light/01-overview.png) |
| The overview title at 2.4× app zoom | [Light](macos/light/02-compact-overview.png) · [Dark](macos/dark/02-compact-overview.png) | [Light](windows/light/02-compact-overview.png) · [Dark](windows/dark/02-compact-overview.png) | [Light](gnome/light/02-compact-overview.png) · [Dark](gnome/dark/02-compact-overview.png) |
| The Inspector after Select All and return to normal zoom | [Light](macos/light/04-selected.png) · [Dark](macos/dark/04-selected.png) | [Light](windows/light/04-selected.png) · [Dark](windows/dark/04-selected.png) | [Light](gnome/light/04-selected.png) · [Dark](gnome/dark/04-selected.png) |

## Source and environment

All captures use product tree `273ff27bcf0c5322e733650755ab9304a446964f`
from `e3d37587bbd29069cddaefea4e1fbccd37c83ad3`. The original desktop
images include platform window chrome. The synthetic ZIP remained unchanged
in the completed replays.

**macOS.** Separate hosted macOS 26.7.2 ARM64 desktops ran the AppKit package
at 900 × 660 points and 1× backing scale. The package was built at CI merge
commit `3812aeba210a6e57f689873fd86a0fe4b71d10d6`, which has the same Git
tree as the product commit. A pointer click focused the archive table before
the native Command-A. Both themes confirmed the heading and the verified
preview after returning to normal zoom. At 2.4×, the property card still
shortens some labels to a few characters. One earlier dark capture from a
shared runner showed horizontal corruption across the upper window. It did
not recur in the two isolated runs. The cause remains unverified.
[Measured replay](macos/replay.json) · [Isolated capture](https://github.com/stokaro/arcforge/actions/runs/47486129168) · [Earlier dark capture](https://github.com/stokaro/arcforge/actions/runs/47485912666)

**Windows 11.** ARM64 ran at 125% system scaling (120 DPI) inside an
isolated 1024 × 768 desktop. The 984 × 736 screenshots show the integrated
title bar and caption controls. UI Automation verified the full overview
heading, Ctrl+A, and the CRC32-verified file preview in light and dark.
The ZIP remained unchanged and the runner restored the original 100%
scale. The first light replay showed the preview but its observer lost an
element rectangle during the Inspector refresh. The repeat handled this
transient state.
[Measured replay](windows/replay.json) · [Native run](https://github.com/stokaro/arcforge/actions/runs/47484982341)

**GNOME Wayland.** Ubuntu 24.04.5 ARM64 ran GNOME Shell 46.0 and Mutter 46.2
in a nested 1440 × 900 Wayland output at 1×. The 900 × 660 ArcForge client was
built with `cargo build --locked -p arcforge`. The unedited 1600 × 1000 PNGs
include the outer Xvfb border. AT-SPI read the full Archive info name at both
zoom levels and confirmed the selected Guide.txt row and CRC32-verified
preview in both themes. At 2.4× the Inspector can require vertical scrolling
to read the property card. At normal zoom the preview, properties, and
collapsed metadata are visible in order.
[Measured replay](gnome/replay.json) · [Native run](https://github.com/stokaro/arcforge/actions/runs/47484011130)

## Reproduce

Create a ZIP with one text file called `Guide.txt`. The fixture captured here
uses the following Python snippet.

```python
from zipfile import ZipFile, ZipInfo

with ZipFile("inspector-overview.zip", "w") as archive:
    entry = ZipInfo("Guide.txt", (2026, 1, 15, 10, 30, 0))
    entry.create_system = 3
    entry.external_attr = 0o100644 << 16
    archive.writestr(entry, b"ArcForge column settings replay\n")
```

Open the file with the Inspector visible. Capture the archive overview at
normal zoom, then use Zoom In fourteen times. Verify Archive and info remain
whole words. With the archive workspace focused, use Select All and wait for
the verified preview. Restore the original zoom and confirm that the selected
file and preview remain visible.

## Release package replay

The [packaged main replay](packaged-main/README.md) verifies the archive overview
with native window chrome on AppKit, Windows, GNOME, and Plasma in both
appearances. It includes the merged heading and property changes and records the
remaining mid-word wrap in the AppKit property card.
