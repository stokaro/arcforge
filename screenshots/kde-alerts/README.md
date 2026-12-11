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

## Every alert on X11 and Wayland

The first runs below cover a few alerts by hand. These runs cover all of
them: 64 different alerts that the interface tests raise
([inventory](inventory/inventory.jsonl)), shown through ArcForge's own
presenter with
[`run_plasma_alerts.sh`](../../crates/platform-linux/README.md#check-every-alert-in-a-plasma-session).
Two alerts count as the same when they have the same question, kind, way to
dismiss and details.

| Session | Result | Dialogs |
| --- | --- | --- |
| KWin Wayland, Breeze Light | [64 of 64 passed](inventory/wayland-light/report.json) | [1](inventory/wayland-light/alerts-1.png), [2](inventory/wayland-light/alerts-2.png), [3](inventory/wayland-light/alerts-3.png), [full size](inventory/wayland-light/discard.png) |
| KWin X11, Breeze Dark | [64 of 64 passed](inventory/x11-dark/report.json) | [1](inventory/x11-dark/alerts-1.png), [2](inventory/x11-dark/alerts-2.png), [3](inventory/x11-dark/alerts-3.png), [full size](inventory/x11-dark/discard.png) |

Passed means, for every alert:

- the companion loaded the Breeze style and showed the expected buttons, the
  default and the focus;
- KWin reported ArcForge's window as the parent and the dialog as modal;
- a click on another row and on another tab of the window behind changed
  nothing;
- Return and Escape gave the answers the alert declares. For Discard, Revert,
  Replace, Reset and Forget All, both keep things as they are.

The dialog sheets show the middle of each desktop frame at half size. The
names of other systems in two alerts (Credential Manager, the macOS menus)
come from tests that cover those systems; Linux users do not see these texts.

The first X11 run found that the window behind some alerts still took clicks
([#756](https://github.com/stokaro/arcforge/issues/756)). On X11 a modal
dialog of another process does not stop the input of its parent, so ArcForge
holds the window still itself, with one rule for all alerts. The same rule
dims the whole toolbar under the password prompt
([#751](https://github.com/stokaro/arcforge/issues/751)):
[X11](inventory/password-x11-light.png),
[Wayland](inventory/password-wayland-dark.png).

Debian 13 ARM64 in a container, KWin 6.3.6, Breeze 6.3.5, Qt 6.8.2,
KDE Frameworks 6.13.0, Xvfb 1440 × 900 at 96 dpi (1×), software OpenGL.
ArcForge is a debug build with the `native-capture` feature from the commit
that added these files. The desktop has no Plasma Shell, so there is no panel
or wallpaper. KWin Wayland shows its own icon in the title bars because
ArcForge's desktop file was not installed in the container.

## Plasma Wayland verification

The helper built with Fedora 44 x64, KWin 6.8.3, Qt 6.11.2, and KDE
Frameworks 6.32.0. KWin's X11 nesting process exited before ArcForge could
connect. The Wayland-nested KWin session under Weston accepted connections
and sent ArcForge its toplevel configure. ArcForge committed its initial
buffer and requested a frame callback. The callback and composed ArcForge
frame were absent when the observer timed out. A separate Qt component
probe exported the owner's handle, then timed out before it observed a
dialog import or modal request. This Fedora 44 setup remains unverified.

## Debian 13 Plasma Wayland

Debian's `libkf6windowsystem6` and `libkf6windowsystem-dev` both reported
`6.13.0-2`. This package includes the external Wayland modality fix from
KWindowSystem 6.14, while its CMake version reports 6.13.0. The baseline
companion did not enable the Wayland path and refused the supplied window
handle. The patched CMake setup enables it when the detected configuration
belongs to the backported development package. A separate configure of the
same 6.13 version with package ownership unavailable kept Wayland disabled.
[Debian backport](https://bugs.debian.org/1107346) · [KDE release notes](https://kde.org/announcements/frameworks/6/6.14.0/)

The matched replay used the same ArcForge ARM64 binary from
[ce3f999](https://github.com/stokaro/arcforge/commit/ce3f9994aac9c62b25ae2f09433c3b3ccc4759a9).
Build it with the pinned Rust 1.100.1 and `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`.
Build and install each Qt companion beside ArcForge using the
[CMake commands](../../crates/platform-linux/README.md#plasma-document-alerts).
The baseline used the GTK helper from
[8fd5f5d](https://github.com/stokaro/arcforge/commit/8fd5f5d435eef8984f023030afa688e856c4005c).
Only the Qt companion changed between the two runs.

The unaltered 1600 × 1000 desktop captures show Plasma Shell 6.3.6,
KWin Wayland `4:6.3.6-1+deb13u1`, Qt `6.8.2+dfsg-9+deb13u2`, and
Breeze `4:6.3.5-1` in light appearance. KWin used QPainter at
1440 × 900 logical pixels, scale 1, inside Weston Pixman at 96 DPI.
ArcForge, the Qt helper, and Plasma Shell ran as native Wayland clients.
XTEST pointer input and xdotool keyboard input arrived through the outer display.

For extraction, create `02-next.zip` with a single Stored entry
`New-file.txt`, timestamp `2026-01-15 10:30:00`, and payload
`ArcForge synthetic fixture: New-file.txt\n`. Select an empty destination
folder through the KDE chooser, then click Continue. For guarded Save, use the
[Unicode Path fixture](../zip-save-review/README.md#reproduce), stage a
rename from `Guide.txt` to `Revised.txt`, and press Ctrl+S.

| Frame | Actual input and result |
| --- | --- |
| [01 · Baseline extraction](debian-13-wayland/01-gtk-fallback.png) | The installed Qt companion rejects the Wayland parent. The extraction confirmation opens in libadwaita. |
| [02 · KDE extraction](debian-13-wayland/02-kde-confirm-extraction.png) | Repeat with the patched Qt build. ArcForge uses Breeze for Extract, Review Metadata, and Cancel. |
| [03 · Outside click](debian-13-wayland/03-outside-click.png) | Click the exposed archive row. The Qt dialog stays in front and the workspace selection stays empty. |
| [04 · Escape](debian-13-wayland/04-canceled-extraction.png) | Escape returns focus to the extraction form. The target directory stays empty. |
| [05 · Review metadata](debian-13-wayland/05-review-extraction-metadata.png) | Continue again and choose Review Metadata. The Breeze dialog shows the permission action and destination before writing. |
| [06 · Extraction complete](debian-13-wayland/06-extraction-complete.png) | Choose Extract with Metadata. The destination contains exactly one file, `New-file.txt`, whose 41 bytes match the source ZIP entry. |
| [07 · Guarded Save](debian-13-wayland/07-save-confirmation.png) | The Breeze review lists the `0x7075` field that the rewrite would drop from both headers. |
| [08 · Save canceled](debian-13-wayland/08-canceled-save.png) | Escape closes the review and restores focus. The rename stays staged, and the ZIP on disk is byte-identical to the input. |

The [protocol excerpts](debian-13-wayland/protocol-excerpts.txt) show
`set_parent_of` and `set_modal` for both Qt confirmations. KWin delivered the
outside pointer event to the archive surface, and ArcForge kept its selection
blocked while the review was pending. The source ZIPs stayed byte-identical
through cancellation and successful extraction. The separate expiration
replay below exercises the production deadline.

## Guarded Save expiration on Plasma Wayland

The ordinary ARM64 application bundle came from clean `main` at
[`e80b564`](https://github.com/stokaro/arcforge/commit/e80b564f785adeda7e6120399c84976aa1360a75).
The installed system companion came from CI at `1ccfbdc`, whose companion
sources match `e80b564`. Both archives matched their published checksums.
[Application bundle](https://github.com/stokaro/arcforge/actions/runs/47132577992/artifacts/15738311545) ·
[Debian companion](https://github.com/stokaro/arcforge/actions/runs/47056651114/artifacts/15693654700)

Debian 13.8 ARM64 ran Plasma Shell and KWin 6.3.6 in a 1440 × 900 Wayland
output within Weston 14.0.2 and a 1600 × 1000 Xvfb screen at 96 DPI.
The 1180 × 780 application client used the light appearance at 1×. The
original frames include the composed desktop and Breeze window decoration.
[Package versions](debian-13-save-expiry/versions.txt)

Use the [Unicode Path fixture](../zip-save-review/README.md#reproduce) to
create `Save Review.zip` with `Guide.txt` and its `0x7075` extra field. Open
the archive, select `Guide.txt`, and rename it to `Revised.txt` through F2.
Press Ctrl+S to raise the Save review. Leave it unanswered, using the
ordinary Standard write profile. After the dialog closes, press Ctrl+S
again without clicking the archive window. Approve only the new review.

| State | Result |
| --- | --- |
| [Owned review](debian-13-save-expiry/01-owned-save-review.png) | The Breeze dialog identifies the destination, staged filename, and the Unicode Path field removed from both headers. The original ZIP is byte-identical and a private Save stage exists. |
| [After expiration](debian-13-save-expiry/02-expired-kept-staged-rename.png) | The helper exited 300.4 seconds after Ctrl+S. The retry instruction is visible, `Revised.txt` remains staged and selected, and the original ZIP and its payload are intact. The private stage is removed. |
| [New review](debian-13-save-expiry/03-fresh-save-review.png) | Ctrl+S reaches the archive without a focus click and opens a fresh owned review. The original ZIP stays unchanged until approval. |
| [After approval](debian-13-save-expiry/04-saved-on-retry.png) | Save publishes the new filename and removes the staged marker. The retry preserves entry bytes and CRC, removes `0x7075` from both headers, and leaves no private stage. |

KWin recorded the installed companion importing the archive surface and
requesting modality for both reviews. Input came through XTEST and was
delivered to the Wayland clients. The replay checked the staged filename
with AT-SPI and inspected the saved ZIP independently with Python. The
observer completed all four UI states and ZIP assertions, then exited on
its search for Qt protocol messages in ArcForge's client log. The compositor
trace supplies those messages. [Observer report](debian-13-save-expiry/replay.json) ·
[KWin protocol excerpt](debian-13-save-expiry/protocol-excerpt.txt)

## Installed Debian companion on Plasma Wayland

The `arcforge-alert-kde` development packages built and installed on native
Debian 13 amd64 and arm64. Each installed the helper and its directory as
root-owned mode 0755, retained the project license, and returned the expected
usage error on an empty request. A fresh amd64 Debian container installed the
package using APT with only declared dependencies and received both the
light and dark Breeze palette files. Removal deleted the system helper.
[Package procedure](../../crates/platform-linux/README.md#debian-13-companion-package)

The images below are original 1600 × 1000 desktop captures of Debian 13
ARM64, Plasma Shell 6.3.6, KWin Wayland `4:6.3.6-1+deb13u1` and Breeze
`4:6.3.5-1` in light appearance. KWin used QPainter within Weston Pixman,
with a 1440 × 900 logical output at scale 1. Qt was
`6.8.2+dfsg-9+deb13u2` and KWindowSystem was `6.13.0-2`. Build the
application and GTK helper from
[8c259fc](https://github.com/stokaro/arcforge/commit/8c259fccfc5c4fb59742443565a0799d3a778d4e)
with `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge -p arcforge-alert-gtk`.
Keep those two executables together in a user-writable directory and install
the ARM64 Debian companion package.

Start ArcForge with the two-entry `broken.zip` fixture described in the
[labwc run](#archive-report-modality-on-labwc-wayland) and use XTEST input in
the outer display to choose **File → Test archive**.

| Frame | Actual input and result |
| --- | --- |
| [01 · Installed Breeze report](debian-13-package/01-installed-qt-report.png) | ArcForge runs the packaged helper from `/usr/libexec/arcforge`. A click on the visible Notes row leaves the selection empty while the report is open. |
| [02 · Expanded Details](debian-13-package/02-installed-qt-details.png) | Choose Show Details. Breeze displays `Guide.txt: Invalid checksum`. |
| [03 · Damaged entry](debian-13-package/03-damaged-entry-selected.png) | Select Damaged Entries dismisses the report and highlights `Guide.txt` with its checksum error in the Inspector. |
| [04 · Older adjacent helper](debian-13-package/04-older-adjacent-helper.png) | Install the pre-backport companion from `2f96724` beside ArcForge and repeat the test. It refuses the Wayland parent. ArcForge uses the installed Debian helper for the Breeze report. |
| [05 · Report after removal](debian-13-package/05-uninstalled-gtk-fallback.png) | Dismiss the report, remove both Qt copies, and repeat the test. The bundled GTK helper displays the report. |

The [protocol excerpts](debian-13-package/protocol-excerpts.txt) show
the packaged Qt report importing the archive's Wayland parent and
requesting modality. The damaged fixture was byte-identical throughout.
Native amd64 packaging was exercised without a GUI replay.

## Extraction results on Plasma Wayland

Debian 13.8 x64 with Plasma 6.3.6 at 1× ran the native extraction confirmation
and report with the installed `arcforge-alert-kde` companion. The workspace
was 1080 × 700 logical pixels and the captures retain Breeze window frames.
In the dark replay the client and the dialog use the dark appearance, while
the parent window title bar stays light in this test session.

| Scene | Light | Dark |
| --- | --- | --- |
| Native completion report | [Breeze dialog](debian-13-extraction-report/light/02-kde-extraction-report.png) | [Breeze dialog](debian-13-extraction-report/dark/02-kde-extraction-report.png) |
| After Done and an archive row click | [Workspace](debian-13-extraction-report/light/04-archive-focus-restored.png) | [Workspace](debian-13-extraction-report/dark/04-archive-focus-restored.png) |
| Interaction record | [Light replay](debian-13-extraction-report/light/replay.json) | [Dark replay](debian-13-extraction-report/dark/replay.json) |

The fixture has `Docs/Guide.txt` and `Root.txt`. After extracting both files,
the driver checked the native information icon. A click on the visible Docs
row left Root.txt selected while the report was open. Copy Destination copied
the exact path and reopened the same report. Return activated Done, and the
same Docs click then selected the folder in the restored archive window.
Both files matched the fixture contents and the original ZIP stayed byte-identical.

The [pinned replay](https://github.com/stokaro/arcforge/blob/f11be4286bc6c8655b0fcd91b752de0d1d3f556e/.github/workflows/plasma-native-extraction-report.yml)
used the source-verified [Linux application](https://github.com/stokaro/arcforge/actions/runs/47646968675/artifacts/15987151537)
from `4ca8944c` and the [Debian helper package](https://github.com/stokaro/arcforge/actions/runs/47641950672/artifacts/15984780435)
from `13b1b9ce`. The helper source is identical between those revisions.
The [original replay artifact](https://github.com/stokaro/arcforge/actions/runs/47647784086/artifacts/15987066494)
includes the composited PNGs, KWin protocol trace, and the executable checksums.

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
runs use the probe-only environment above. The separate
[Debian package replay](#installed-debian-companion-on-plasma-wayland) covers
the same report in nested Plasma Wayland.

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
