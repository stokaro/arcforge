# Plasma document alerts

## ArcForge on KWin X11

The original desktop captures use an ArcForge Linux x64 build from
`c2de4ae754aded7d7bcb800cccf8c3d58f7aaf22`. Build with
`cargo build --locked -p arcforge` (Rust 1.100.1), and install the
[Qt companion](../../crates/platform-linux/README.md#plasma-document-alerts)
beside it. The fixture archives contain two Stored records, `Guide.txt`
and `Notes.txt`. The damaged fixture changes one byte of the stored
`Guide.txt` data after the ZIP is written, retaining its original CRC.

Debian 13 x64, KWin 6.3.6, Breeze 6.3.5, Qt 6.8.2 and KDE Frameworks
6.13.0. Xvfb uses a 1440 × 960 output at 96 dpi (1×). The ArcForge client
is 1280 × 840. These captures include the KWin window frames. The first
three use the system light appearance. Test Archive uses ArcForge's Dark
setting while the desktop stays light. Discard also uses system light.

| Scene | Actual input and result |
| --- | --- |
| [Revert](arcforge-x11/01-revert-default-cancel.png) and [retained rename](arcforge-x11/02-rename-preserved.png) | Rename `Guide.txt` to `Edited.txt` using F2. Choose File → Revert to saved, then press Return. Cancel takes effect, the rename remains staged, and the original ZIP bytes match. |
| [Unsaved changes](arcforge-x11/03-unsaved-changes.png) | With the rename still staged, choose File → Close archive. Save has focus. Press Escape and verify that the archive and staged rename remain open. |
| [Discard](arcforge-x11/06-discard-default-cancel.png) | With the rename still staged, replace the source on disk with a ZIP containing the same entries and a new archive comment. Press Ctrl+S to reach the source-changed error. Choose File → Close archive and press Return. Cancel takes effect, the rename remains staged, and the replacement ZIP bytes match. |
| [Integrity report](arcforge-x11/04-integrity-report-expanded.png) and [damaged entry selected](arcforge-x11/05-damaged-entry-selected.png) | Open the damaged fixture and choose File → Test archive. Click Show Details and read `Guide.txt: Invalid checksum`. Click Select Damaged Entries and verify that the Inspector shows the same error for the single selected row. The original ZIP bytes match. |

The [X11 observer trace](arcforge-x11/trace.json) records the Qt helper's
actual options and its window properties. For each scene, the helper
received ArcForge's XID and KWin reported both the matching transient
parent and the modal state. The workspace menu and panes render, the
dialog text and focus remain readable, and selection returns to the
Outline after dismissal. The right edge of the Ratio column is clipped
at this 1280-point workspace width with both panes open. That layout gap
belongs to [issue #334](https://github.com/stokaro/arcforge/issues/334).

## Plasma Wayland verification

The helper built with Fedora 44 x64, KWin 6.8.3, Qt 6.11.2, and KDE
Frameworks 6.32.0. KWin's X11 nesting process exited before ArcForge could
connect. The Wayland-nested KWin session under Weston accepted connections
and sent ArcForge its toplevel configure. ArcForge committed its initial
buffer and requested a frame callback. The callback and composed ArcForge
frame were absent when the observer timed out. A separate Qt component
probe exported the owner's handle, then timed out before it observed a
dialog import or modal request. End-to-end Wayland ownership, modality and
appearance remain unverified.

## Archive report modality on labwc Wayland

This regression was reproduced with ArcForge and the Qt Breeze companion
under labwc 0.9.6 on Fedora 44 x64. The outer Xvfb screen was 1600 × 1000
at 96 dpi (1×), and the nested Wayland output was 1024 × 768. These light
appearance frames include the labwc window decorations. The Qt 6.11.2
companion used the Breeze 6.8.3 style and the generic Qt platform theme in
the isolated session. The probe launched ArcForge with the session bus and
removed the temporary `DBUS_SESSION_BUS_ADDRESS` only for the Qt companion.

The before scenes use the [Linux main bundle](https://github.com/stokaro/arcforge/actions/runs/46908925223)
and the Qt companion built from their common source
`2c3b6b0bd7e595735983fb8837d63929f2ec91a6`. The after scenes use the
[patched Linux bundle](https://github.com/stokaro/arcforge/actions/runs/46929061313)
from `a0c7bd2b3b90594cc3aa7fcca5f523de06a19630` and the same Qt companion.
To reproduce the fixture, write
`Guide.txt` with `ARC_TEST_REPORT_ENTRY_BYTES\n` and `Notes.txt` with
`Notes from the ArcForge fixture.\n` in that order as Stored ZIP entries.
Use the January 15, 2026 10:30:00 timestamp and Unix mode `0600` for both.
In `broken.zip`, change the first data byte of `Guide.txt` at offset 39
from `A` to `X` and retain the original CRC. Testing and dismissal leave
the fixture bytes unchanged.

| Scene | Actual input and result |
| --- | --- |
| [Parent row click](labwc-wayland/01-parent-row-click-before.png) | Choose File → Test archive and click `Notes.txt` above the open report. ArcForge highlights the intact entry and switches the Inspector to its preview. |
| [Report Details](labwc-wayland/02-report-details-before.png) | Click Show Details. The dialog displays `Guide.txt: Invalid checksum` while `Notes.txt` remains selected behind it. |
| [Parent row click after the fix](labwc-wayland/03-parent-row-click-after.png) | Repeat the same click. The archive stays unselected and Archive info remains in the Inspector. |
| [Parent close after the fix](labwc-wayland/04-parent-close-after.png) | Click the × in ArcForge's title bar. The report and parent window remain open. |
| [Report Details after the fix](labwc-wayland/05-report-details-after.png) | Show Details still displays the invalid checksum. |
| [Damaged entry selected](labwc-wayland/06-damaged-entry-selected.png) | Select Damaged Entries closes the report and highlights `Guide.txt` with its test verdict in the Inspector. |
| [Parent row click after dismissal](labwc-wayland/07-parent-click-after-dismissal.png) | Click `Notes.txt` again. ArcForge selects it and shows its preview. |

The [before](labwc-wayland/protocol-before.txt) and
[after traces](labwc-wayland/protocol-after.txt) confirm that the Qt client
imported ArcForge's handle, set the transient parent, and requested modality.
Wayland delivered the parent click in both runs and the parent close request
in the patched run. After the fix, the workspace held both actions until the
report closed. With the temporary bus address passed to Qt, repeat attempts
had stopped at the initial `wl_display.get_registry` request. The captured
runs use the probe-only environment above. Full Plasma Wayland remains unverified.

## Component coverage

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
macOS and Windows use their separate dialog presenters.
