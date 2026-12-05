# Plasma Wayland workspace at 200%

The replay used the Linux ARM64 development package from
[run 47402743828](https://github.com/stokaro/arcforge/actions/runs/47402743828).
The package checksum and [build metadata](build-info.json) identify clean
source [c5887be8](https://github.com/stokaro/arcforge/commit/c5887be8997b8d6e28f7d653d8d5187a2055a198).

Debian 13.8 ARM64 hosted Plasma and KWin 6.3.6 with Breeze. Weston 14.0.2
provided a 3120 × 2080 output at 2× for nested KWin, also configured at
2× with a 2880 × 1800 mode. The [outer](weston-output.txt)
and [inner](wayland-info.txt) Wayland output records show both scales.
[KScreen](outputs.txt) reported a 1440 × 900 logical monitor at scale 2.
The text record removes terminal color escapes and trailing whitespace. Plasma confirmed
[Breeze Light](light-color-scheme.txt) and [Breeze Dark](dark-color-scheme.txt).
ArcForge received Wayland preferred scale 240 and attached 2560 × 1600
buffers for the 1280 × 800 client, and 1800 × 1320 buffers for the
900 × 660 client. The original, uncropped 3200 × 2200 frames show the
composed Plasma desktop and the real KWin window decorations within
Weston and Xvfb. See the [package versions](versions.txt)
and [light](light/replay.json) and [dark](dark/replay.json) client reports.

| Scene | Light | Dark | Readiness |
| --- | --- | --- | --- |
| Normal startup | [Frame](light/normal/empty/01-empty-workspace.png) | [Frame](dark/normal/empty/01-empty-workspace.png) | Application menu, command strip, Files, Open and New Archive, and empty Inspector message. |
| Normal image inspection | [Frame](light/normal/archive/02-image-inspector.png) | [Frame](dark/normal/archive/02-image-inspector.png) | Ratio visible at rest. The selected PNG preview, properties, and collapsed metadata appear in order. |
| Compact startup | [Frame](light/compact/empty/01-empty-workspace.png) | [Frame](dark/compact/empty/01-empty-workspace.png) | Menu, command strip, both panes and startup actions fit. |
| Compact image inspection | [Frame](light/compact/archive/02-image-inspector.png) | [Frame](dark/compact/archive/02-image-inspector.png) | The image, properties, and collapsed metadata are visible. Trailing columns extend beyond the table viewport. |
| Compact trailing column | [Frame](light/compact/archive/03-trailing-column.png) | [Frame](dark/compact/archive/03-trailing-column.png) | A pointer drag of the horizontal scrollbar reveals Ratio while the row stays selected and the PNG stays visible. |

## Reproduce

1. Use a disposable Debian 13 ARM64 desktop session with KWin Wayland,
   Plasma, Breeze, KScreen, Weston, Xvfb, xdotool, wayland-utils,
   ImageMagick, Python 3, Tesseract English, dbus-x11, libglib2.0-bin, and
   the Mesa EGL and DRI libraries. Give the replay its own non-root user.
   Copy the packaged KWin executable to `/opt/kwin-wayland-unprivileged`
   with mode 0755 for the nested session.
2. Extract the verified package into `/opt/package`. Copy the
   [session launcher](replay/session.sh) and [driver](replay/plasma_workspace.py)
   to `/opt/replay` along with the repository's
   `check_wayland_window_captions.py`, `check_x11_archive_open_scroll.py`,
   and `check_wayland_archive_close.py`.
3. Generate the original fixture with
   `python3 scripts/generate_ui_fixture.py /opt/replay/workspace-demo.zip --images`.
   Run `bash /opt/replay/session.sh /path/to/empty/output` as the non-root
   replay user. The launcher applies the scale through KScreen, then
   runs each size and workspace state in Breeze Light and Dark.
4. In Outline, the driver expands Photos and selects Color-study.png
   with keyboard navigation. At compact width it drags the scrollbar
   through the nested compositor and checks the header position of Ratio
   and the verified selection. Review the saved frames for the image,
   property card, and closed metadata disclosure. The fixture stays
   byte-for-byte unchanged.

The replay covers Plasma 6.3.6 Wayland at 200% in [#475](https://github.com/stokaro/arcforge/issues/475)
and [#476](https://github.com/stokaro/arcforge/issues/476). The full command inventory,
fractional scales, and physical monitor behavior have separate coverage.
