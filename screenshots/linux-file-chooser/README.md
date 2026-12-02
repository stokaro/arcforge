# Linux Wayland archive chooser

## GTK portal on Ubuntu 24.04 ARM64

The native GTK FileChooser completed three Open requests from an exact-main ArcForge build. The GTK backend imported the window identifier with `xdg-foreign` and called `set_parent_of` on its picker surface.

| Capture | Observed behavior |
| --- | --- |
| [01 · GTK portal opens](ubuntu-24-04-arm64/01-gtk-portal.png) | Click Open with `First.txt` selected. The picker starts in the current archive's directory and displays both ZIPs. |
| [02 · Click outside the picker](ubuntu-24-04-arm64/02-parent-click.png) | Click the exposed part of ArcForge's inspector. The dialog stays in front and Mutter sends no keyboard-focus event to ArcForge. |
| [03 · Keyboard after Escape](ubuntu-24-04-arm64/03-focus-after-escape.png) | Press Escape. Mutter returns keyboard focus to ArcForge with `First.txt` still selected. Press Down without clicking the workspace to select and preview `Second.txt`. |
| [04 · Archive accepted](ubuntu-24-04-arm64/04-archive-accepted.png) | Reopen with Ctrl+O. Select `02-next.zip` in the GTK list and click Select. The table shows `New-file.txt`. In a third Open, the explicit Cancel button preserves that archive and its selected row. Both ZIPs pass their pre-run SHA-256 checks. |

The monitored portal response codes were `2` for Escape, `0` for Select, and `1` for the Cancel button. Both dismissal paths returned control to ArcForge without choosing a file. The successful response contained the fixture's local file URI. [Request and response contract](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Request.html)

Built from [ce3f999](https://github.com/stokaro/arcforge/commit/ce3f999) with `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge` and Rust 1.100.1. The disposable Ubuntu ARM64 session used Mutter `46.2-1ubuntu0.24.04.18`, GTK 3 `3.24.41-4ubuntu1.3`, XDG portal `1.18.4-1ubuntu2.24.04.3`, and GTK portal `1.15.1-1build2`. FileChooser reported interface version 3. Display and fixture setup match the x64 replay below. This covers the Open picker under nested Mutter. Full GNOME Shell, Plasma, and the Save and folder-choice flows remain open in this Wayland matrix.

## Zenity fallback on Ubuntu 24.04 x64 with nested Mutter

ArcForge sent OpenFile with a nonempty Wayland parent identifier and the current archive's directory. The portal frontend returned `org.freedesktop.DBus.Error.AccessDenied` with `Portal operation not allowed: Unable to open /proc/<pid>/root` before calling the GTK backend. Pinned rfd 0.18.0 opened Zenity as its fallback. [XDG File Chooser contract](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.FileChooser.html) · [rfd portal and fallback code](https://docs.rs/crate/rfd/0.18.0/source/src/backend/xdg_desktop_portal.rs)

| Capture | Observed behavior |
| --- | --- |
| [01 · Zenity opens](ubuntu-24-04-x64/01-zenity-fallback.png) | Click Open with `First.txt` selected. The native fallback appears over the workspace. |
| [02 · Parent raised](ubuntu-24-04-x64/02-parent-raised.png) | Click the exposed part of the second row. Mutter raises ArcForge over the still-running chooser. The first row stays selected and the workspace remains dimmed. |
| [03 · Keyboard after Cancel](ubuntu-24-04-x64/03-focus-after-cancel.png) | In a fresh replay, click Cancel with the chooser in front. Press Down without clicking the archive table. `Second.txt` becomes selected and appears in the inspector. |
| [04 · Archive accepted](ubuntu-24-04-x64/04-archive-accepted.png) | Reopen with Ctrl+O. Enter the absolute path to `02-next.zip` using Ctrl+L. The table shows `New-file.txt` and both source archives pass their pre-run SHA-256 checks. |

The window-ownership gap here is the Zenity fallback under Mutter. GTK portal ownership, cancellation, and focus remain unverified in this environment. Full GNOME Shell and Plasma sessions are separate checks. The existing [native capture workflow](../../docs/native-captures.md) records the GTK FileChooser under X11 with Openbox.

### Environment and replay

- ArcForge development binary built directly from [84aa7c3](https://github.com/stokaro/arcforge/commit/84aa7c3) with the pinned Rust 1.100.1 toolchain. Compared with main at [ce3f999](https://github.com/stokaro/arcforge/commit/ce3f999), the application difference is the toolbar Settings layout. The file-chooser path is identical.
- Ubuntu 24.04 x64 in a disposable container, Mutter `46.2-1ubuntu0.24.04.18`, GTK `4.14.5+ds-0ubuntu0.10`, XDG portal `1.18.4-1ubuntu2.24.04.3`, GTK portal `1.15.1-1build2`, and FileChooser interface version 3. Isolated session D-Bus passed the nested Wayland display to the GTK backend. The session's `portals.conf` preferred GTK for FileChooser.
- Actual light-theme 1600 × 1000 Xvfb desktop captures at 96 dpi. The nested Mutter output is 1440 × 900 logical pixels at scale 1. Xwayland was disabled and ArcForge ran with `DISPLAY` unset. XTEST sent pointer events through Mutter, and `xdotool` sent the keyboard input.
- `01-first.zip` contains three original Stored text entries, `First.txt`, `Second.txt`, and `Third.txt`. `02-next.zip` contains `New-file.txt`. For each entry, store the text `ArcForge synthetic fixture: <entry>` followed by a newline and use the ZIP timestamp `2026-01-15 10:30:00`. Open the first fixture on startup.
- To identify which picker is visible, monitor `org.freedesktop.portal.FileChooser` and `org.freedesktop.impl.portal.FileChooser` method calls, D-Bus error replies, and `org.freedesktop.portal.Request.Response`. The two Open requests in the diagnostic replay both returned AccessDenied before the backend call. Zenity was an active process when the first chooser was visible.
