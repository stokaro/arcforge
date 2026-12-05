# Compact Inspector properties

At 2.4× app zoom the archive property card puts each label above its value.
Short windows can require scrolling to see the lower properties. A long word
can wrap within the label when it exceeds the whole card width. Returning to
normal zoom places the labels beside their values again.

| Scene | macOS | Windows 11 | GNOME Wayland |
| --- | --- | --- | --- |
| Ordinary rows | [Light](macos/light/01-overview.png) | [Light](windows/light/01-overview.png) | [Light](gnome/light/04-restored-overview.png) |
| Stacked rows at 2.4× | [Light](macos/light/02-compact-overview.png) · [Dark](macos/dark/02-compact-overview.png) | [Light](windows/light/02-compact-overview.png) · [Dark](windows/dark/02-compact-overview.png) | [Light](gnome/light/02-compact-overview.png) · [Dark](gnome/dark/02-compact-overview.png) |
| Lower properties after scrolling | — | [Light](windows/light/03-compact-compressed.png) · [Dark](windows/dark/03-compact-compressed.png) | [Light](gnome/light/03-compact-compressed.png) · [Dark](gnome/dark/03-compact-compressed.png) |

## Source and environment

The original desktop images include platform window chrome. Each replay uses
the product tree of `5af03c6ac043fc578eee73fded2178da3a908b38` and leaves the
synthetic ZIP unchanged. The committed frames show the archive-level card.
The renderer test separately covers a longer entry property with Cyrillic
characters.

**macOS.** Hosted macOS 26.7.2 ARM64 used a 900 × 660 point AppKit window at
1×. Vision measured `Size` beside `96 bytes`, above it at 2.4×, and beside
it again after Zoom Out. The light package came from CI merge commit
`c84b46681291927b180522a3f198d92a5aaa4a0f`, whose Git tree matches
`5af03c6a`. The dark package was built directly from `5af03c6a`.
The compact light frame has empty file-icon slots. The dark frame shows
the icons. Icon loading remains a separate observation.
[Light report](macos/light/replay.json) · [Light replay](https://github.com/stokaro/arcforge/actions/runs/47489566726/job/145578951932) ·
[Dark report](macos/dark/replay.json) · [Dark replay](https://github.com/stokaro/arcforge/actions/runs/47488515282/job/145575638887)

**Windows 11.** ARM64 build 26200 used 125% system scaling (120 DPI) in an
isolated 1024 × 768 desktop. The 984 × 736 originals include the caption.
UI Automation measured the count next to Entries, below it at
2.4×, and beside it again after Zoom Out. Win32 wheel input revealed the
lower rows. The runner restored the original 96 DPI.
[Measured replay](windows/replay.json) · [Native run](https://github.com/stokaro/arcforge/actions/runs/47488653341)

**GNOME Wayland.** Ubuntu 24.04.5 ARM64 ran GNOME Shell 46.0 and Mutter 46.2
in a nested 1440 × 900 output at 1×. The originals are 1600 × 1000 pixels,
including the outer Xvfb border. AT-SPI measured the 900 × 660 ArcForge
client. A native scrollbar drag brought the lower rows into the viewport.
[Measured replay](gnome/replay.json) · [Native run](https://github.com/stokaro/arcforge/actions/runs/47489394502)

## Reproduce

Create `property-demo.zip` with three regular files. This is the exact
synthetic fixture used by the replays.

```python
from zipfile import ZipFile, ZipInfo

with ZipFile("property-demo.zip", "w") as archive:
    for name in ("Guide.txt", "Notes.txt", "Readme.txt"):
        entry = ZipInfo(name, (2026, 1, 15, 10, 30, 0))
        entry.create_system = 3
        entry.external_attr = 0o100644 << 16
        archive.writestr(entry, b"ArcForge property layout replay\n")
```

Open the ZIP at 900 × 660 with the Inspector visible and no file selected.
Use Zoom In fourteen times, scroll to the `Entries` and `Compressed`
properties, then use Zoom Out fourteen times. Verify each label and its
value remain readable and the ordinary rows are restored.
