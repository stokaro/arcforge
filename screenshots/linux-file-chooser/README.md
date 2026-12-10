# Linux archive chooser

## GTK portal on Ubuntu 24.04 ARM64

The native GTK FileChooser completed three Open requests from an exact-main ArcForge build. The GTK backend imported the window identifier with `xdg-foreign` and called `set_parent_of` on its picker surface.

| Capture | Observed behavior |
| --- | --- |
| [01 · GTK portal opens](ubuntu-24-04-arm64/01-gtk-portal.png) | Click Open with `First.txt` selected. The picker starts in the current archive's directory and displays both ZIPs. |
| [02 · Click outside the picker](ubuntu-24-04-arm64/02-parent-click.png) | Click the exposed part of ArcForge's inspector. The dialog stays in front and Mutter sends no keyboard-focus event to ArcForge. |
| [03 · Keyboard after Escape](ubuntu-24-04-arm64/03-focus-after-escape.png) | Press Escape. Mutter returns keyboard focus to ArcForge with `First.txt` still selected. Press Down without clicking the workspace to select and preview `Second.txt`. |
| [04 · Archive accepted](ubuntu-24-04-arm64/04-archive-accepted.png) | Reopen with Ctrl+O. Select `02-next.zip` in the GTK list and click Select. The table shows `New-file.txt`. In a third Open, the explicit Cancel button preserves that archive and its selected row. Both ZIPs pass their pre-run SHA-256 checks. |

The monitored portal response codes were `2` for Escape, `0` for Select, and `1` for the Cancel button. Both dismissal paths returned control to ArcForge without choosing a file. The successful response contained the fixture's local file URI. [Request and response contract](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Request.html)

Built from [ce3f999](https://github.com/stokaro/arcforge/commit/ce3f999) with `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge` and Rust 1.100.1. The disposable Ubuntu ARM64 session used Mutter `46.2-1ubuntu0.24.04.18`, GTK 3 `3.24.41-4ubuntu1.3`, XDG portal `1.18.4-1ubuntu2.24.04.3`, and GTK portal `1.15.1-1build2`. FileChooser reported interface version 3. Display and fixture setup match the x64 replay below. This covers the Open picker under nested Mutter. Full GNOME Shell and the GTK Save and folder-choice flows remain open in this Wayland matrix.

## KDE portal on Debian 13 ARM64

The KDE backend handled the actual ArcForge Open, extraction folder, and listing Save requests. Qt imported the parent's Wayland toplevel through `zxdg_importer_v2`, called `set_parent_of` on the dialog surface, and sent `xdg_dialog_v1.set_modal()`. An outside click left the chooser above ArcForge and produced no keyboard-focus event for the parent while the dialog was open.

| Capture | Observed behavior |
| --- | --- |
| [01 · KDE Open](debian-13-arm64/01-kde-portal.png) | Select `First.txt` and click Open. The Breeze chooser starts in the archive's directory and shows both ZIPs. |
| [02 · Click outside the picker](debian-13-arm64/02-parent-click.png) | Click the exposed left portion of the second archive row. The picker remains in front and the original selection stays visible. |
| [03 · Keyboard after Escape](debian-13-arm64/03-focus-after-escape.png) | Escape dismisses the picker and returns focus to ArcForge with the original selection. Down then selects and previews `Second.txt` without a workspace click. |
| [04 · Archive accepted](debian-13-arm64/04-archive-accepted.png) | Reopen with Ctrl+O, select `02-next.zip`, and click Open. The table shows `New-file.txt`. |
| [05 · Extraction folder](debian-13-arm64/05-extraction-folder.png) | Choose Extract → Extract all. Escape cancels the native folder picker. The opened archive and both original files remain intact, and no extraction output appears beside the fixtures. |
| [06 · Listing Save](debian-13-arm64/06-save-listing.png) | Choose File → Export listing → Full archive → CSV. Enter a new absolute path in the disposable user's home and accept the native Save dialog. |
| [07 · Listing exported](debian-13-arm64/07-listing-exported.png) | The workspace reports the exported listing. Parsing the CSV found archive scope and exactly one entry, `New-file.txt`. |

The portal response sequence was `1`, `0`, `1`, `0` for Open dismissal, Open acceptance, folder dismissal, and Save acceptance. Both source archives passed the pre-run SHA-256 checks after the four requests. The Save run covers CSV listing export. Archive Save As and successful extraction through this chooser remain open.

The ArcForge binary is the same exact-main `ce3f999` ARM64 build as in the GTK replay. The session used Debian 13, KWin Wayland `6.3.6-1+deb13u1`, Plasma Shell `6.3.6-2`, Qt `6.8.2+dfsg-9+deb13u2`, XDG portal `1.20.3+ds-1`, KDE portal `6.3.5-1`, and FileChooser interface version 4. A byte-identical KWin copy ran without the package's optional scheduling capability. Weston Pixman hosted KWin's QPainter output at 1440 × 900 logical pixels, scale 1, inside a 1600 × 1000 Xvfb desktop at 96 dpi. ArcForge, Plasma Shell, and the KDE backend were Wayland clients inside KWin. XTEST and xdotool drove the outer display.

A separate Fedora 44 ARM64 replay with Plasma 6.8.3 remains unverified. Its nested X11 route required DRI3 1.2 and the Xvfb host lacked it. KWin's Wayland-host route accepted native surfaces through Weston but reported inactive compositing and never displayed ArcForge in that container.

## Zenity fallback on Ubuntu 24.04 x64 with nested Mutter

ArcForge sent OpenFile with a nonempty Wayland parent identifier and the current archive's directory. The portal frontend returned `org.freedesktop.DBus.Error.AccessDenied` with `Portal operation not allowed: Unable to open /proc/<pid>/root` before calling the GTK backend. Pinned rfd 0.18.0 opened Zenity as its fallback. [XDG File Chooser contract](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.FileChooser.html) · [rfd portal and fallback code](https://docs.rs/crate/rfd/0.18.0/source/src/backend/xdg_desktop_portal.rs)

| Capture | Observed behavior |
| --- | --- |
| [01 · Zenity opens](ubuntu-24-04-x64/01-zenity-fallback.png) | Click Open with `First.txt` selected. The native fallback appears over the workspace. |
| [02 · Parent raised](ubuntu-24-04-x64/02-parent-raised.png) | Click the exposed part of the second row. Mutter raises ArcForge over the still-running chooser. The first row stays selected and the workspace remains dimmed. |
| [03 · Keyboard after Cancel](ubuntu-24-04-x64/03-focus-after-cancel.png) | In a fresh replay, click Cancel with the chooser in front. Press Down without clicking the archive table. `Second.txt` becomes selected and appears in the inspector. |
| [04 · Archive accepted](ubuntu-24-04-x64/04-archive-accepted.png) | Reopen with Ctrl+O. Enter the absolute path to `02-next.zip` using Ctrl+L. The table shows `New-file.txt` and both source archives pass their pre-run SHA-256 checks. |

The window-ownership gap here is the Zenity fallback under Mutter. GTK portal ownership, cancellation, and focus remain unverified in this environment. The KDE Wayland result above uses a separate nested desktop session. Full GNOME Shell remains open. The existing [native capture workflow](../../docs/native-captures.md) records the GTK FileChooser under X11 with Openbox.

### Environment and replay

- ArcForge development binary built directly from [84aa7c3](https://github.com/stokaro/arcforge/commit/84aa7c3) with the pinned Rust 1.100.1 toolchain. Compared with main at [ce3f999](https://github.com/stokaro/arcforge/commit/ce3f999), the application difference is the toolbar Settings layout. The file-chooser path is identical.
- Ubuntu 24.04 x64 in a disposable container, Mutter `46.2-1ubuntu0.24.04.18`, GTK `4.14.5+ds-0ubuntu0.10`, XDG portal `1.18.4-1ubuntu2.24.04.3`, GTK portal `1.15.1-1build2`, and FileChooser interface version 3. Isolated session D-Bus passed the nested Wayland display to the GTK backend. The session's `portals.conf` preferred GTK for FileChooser.
- Actual light-theme 1600 × 1000 Xvfb desktop captures at 96 dpi. The nested Mutter output is 1440 × 900 logical pixels at scale 1. Xwayland was disabled and ArcForge ran with `DISPLAY` unset. XTEST sent pointer events through Mutter, and `xdotool` sent the keyboard input.
- `01-first.zip` contains three original Stored text entries, `First.txt`, `Second.txt`, and `Third.txt`. `02-next.zip` contains `New-file.txt`. For each entry, store the text `ArcForge synthetic fixture: <entry>` followed by a newline and use the ZIP timestamp `2026-01-15 10:30:00`. Open the first fixture on startup.
- To identify which picker is visible, monitor `org.freedesktop.portal.FileChooser` and `org.freedesktop.impl.portal.FileChooser` method calls, D-Bus error replies, and `org.freedesktop.portal.Request.Response`. The two Open requests in the diagnostic replay both returned AccessDenied before the backend call. Zenity was an active process when the first chooser was visible.

## Missing chooser backends on Ubuntu 24.04 x64

Openbox hosted an X11 workspace at 1600 × 1000 and 96 DPI, with light appearance and native window decorations in both original composed frames. The [replay](https://github.com/stokaro/arcforge/blob/06e78c956ebad1ff4019c89d39670733bb0383d8/scripts/check_x11_picker_no_backend.py) creates `PickerDemo.zip` with one synthetic `Guide Notes.txt` entry. With that entry selected and previewed, XTEST sends Ctrl+O against a missing session-bus socket and an empty tool directory on `PATH`.

| Capture | Observed behavior |
| --- | --- |
| [No portal, GTK helper, or Zenity](ubuntu-24-04-x64-no-backend/01-picker-unavailable.png) | The workspace reports the portal and missing helper, gives setup guidance, and keeps focus, the preview, and the selected row. |
| [Escape with the bundled GTK helper](ubuntu-24-04-x64-no-backend/02-escape-keeps-selection.png) | The native dialog opened with the workspace as its transient owner. Escape returned focus and preserved the selected row and preview. |

Both routes used the same byte-identical executable from the checksum-verified `06e78c95` development package. Both kept the original ZIP bytes. The [baseline from main `94e81b59`](https://github.com/stokaro/arcforge/actions/runs/48048389372/artifacts/16163100331) passed the Escape control but showed no diagnostic with both fallbacks unavailable. The [fixed run](https://github.com/stokaro/arcforge/actions/runs/48049080429/artifacts/16163810056) includes both original reports and frames. This replay covers the Linux Open picker failure and cancellation scenario from [#41](https://github.com/stokaro/arcforge/issues/41).
