# Plasma alert component

These KWin X11 captures exercise ArcForge's optional Qt alert executable for
[issue #210](https://github.com/stokaro/arcforge/issues/210). The owner is a
synthetic X11 fixture window created with `xmessage`. The frames are crops of
the native desktop and include KWin's window chrome.

Debian 13 x64, KWin 6.3.6, Qt Widgets 6.8.2, KDE Frameworks 6.13.0,
Breeze 6.3.5 with the Qt SVG plugin, and Xvfb at 1440 × 900 and 96 dpi
(1×). The parent was 880 × 500. The fixture uses synthetic archive and entry
names passed to the executable as arguments. Build a Release executable
with the [CMake commands](../../crates/platform-linux/README.md#plasma-document-alerts).
The source is based on `ebe4ae3106ba18976e2de0f4a99bc0b5cc1009c3`.
The captured `main.cpp` has SHA-256
`96eba7fd220d38129e7bbbd0c2fabf154573b12e50484352df17679727ffd3ed`.

| Scene | Input and observation |
| --- | --- |
| [Discard](kde-x11/01-discard-return.png) | System light appearance. Give the fixture's XID to `--parent=x11:…`, set `dismiss` as the Cancel response, the default, and the close action, then press Return. The process returned `dismiss`. The Revert fixture returned the same response on Return. |
| [Archive report](kde-x11/02-report-details.png) | Launch with `--color-scheme=dark`, the CRC mismatch as `--details`, and Select Damaged Entries as the second action. Click Show Details, verify that the dialog expands, then use Alt+S. The process returned the separate action's ID. |

All four cases loaded the Breeze 6 style. The harness read the fixture's
XID from `WM_TRANSIENT_FOR` and `_NET_WM_STATE_MODAL` from each dialog.
Closing stdin also dismissed a pending review through its Cancel response.
Full ArcForge window captures on Plasma and the composed Wayland dialog
remain pending. macOS and Windows do not run this executable.
