# Owned Linux file chooser fallback

The portable Linux build keeps the desktop FileChooser portal as the first choice. If the portal call fails, the bundled GTK chooser attaches to ArcForge using the same parent window identifier. A dismissal ends the request. The [baseline replay](https://github.com/stokaro/arcforge/blob/ffd06f8d3eb09bf61d7c80c82a536fc1d2454de1/screenshots/linux-file-chooser/README.md#zenity-fallback-on-ubuntu-2404-x64-with-nested-mutter) showed the unowned fallback disappearing behind ArcForge on the same kind of x64 test session.

## GTK fallback on Ubuntu 24.04 x64

The portal frontend denied OpenFile and SaveFile before the GTK portal backend was called. The bundled helper opened the file panels. The Mutter protocol trace recorded the helper's `zxdg_imported_v1.set_parent_of` for each one.

| Capture | Observed behavior |
| --- | --- |
| [01 · Click outside the picker](ubuntu-24-04-x64/01-owned-after-parent-click.png) | Select `First.txt`, click Open, then click the exposed part of the second archive row. The picker stays in front and the current selection remains visible. ArcForge receives no keyboard-focus event while the chooser is up. |
| [02 · Keyboard after Escape](ubuntu-24-04-x64/02-focus-after-escape.png) | Escape dismisses the chooser and restores focus without changing the open archive. Down selects and previews `Second.txt` without clicking the workspace. |
| [03 · Archive accepted](ubuntu-24-04-x64/03-archive-accepted.png) | Reopen with Ctrl+O, select `02-next.zip`, and click Open. The table shows `New-file.txt`. |
| [04 · Save listing](ubuntu-24-04-x64/04-save-listing.png) | File → Export listing → Full archive → CSV opens the owned GTK Save panel. Choose Home, enter a new filename, and click Save. |
| [05 · Listing exported](ubuntu-24-04-x64/05-listing-exported.png) | The workspace reports one exported record. Parsing the CSV found archive scope and exactly one entry, `New-file.txt`. |
| [06 · Extraction folder](ubuntu-24-04-x64/06-extraction-folder.png) | Extract → Extract all opens the GTK folder picker. Escape leaves the current archive open and creates no extraction output beside the fixtures. |


## GTK portal on Ubuntu 24.04 ARM64

The same source used the actual GTK portal in an independent Linux environment. The backend received the OpenFile call and imported ArcForge's Wayland parent. Escape returned response `2`, dismissed the picker, and restored keyboard focus. Down previewed `Second.txt`. Another Ctrl+O and Select returned response `0` and opened `02-next.zip`.

| Capture | Observed behavior |
| --- | --- |
| [01 · GTK portal](ubuntu-24-04-arm64/01-gtk-portal.png) | The ordinary portal starts in the current archive's directory. |
| [02 · Keyboard after Escape](ubuntu-24-04-arm64/02-focus-after-escape.png) | The selected row and preview follow the Down key immediately after the portal closes. |

## GTK fallback on Ubuntu 24.04 X11 x64

The same x64 binary ran as a native X11 client under Openbox in a separate Xvfb session. After the portal call failed, `xprop` confirmed that the fallback's `WM_TRANSIENT_FOR` matched ArcForge's XID and that it had `_NET_WM_STATE_MODAL` and `_NET_WM_WINDOW_TYPE_DIALOG`. A click on ArcForge left the chooser active. Escape reactivated ArcForge. After the dismissal completed, Down selected and previewed `Second.txt` without a workspace click.

| Capture | Observed behavior |
| --- | --- |
| [01 · Owned X11 chooser](ubuntu-24-04-x11-x64/01-owned-chooser.png) | The GTK chooser remains above its X11 parent after a click on the ArcForge command bar. |
| [02 · Keyboard after Escape](ubuntu-24-04-x11-x64/02-focus-after-escape.png) | The same archive is open and the selected row has moved to `Second.txt`. |

## KDE portal on Debian 13 ARM64

The KDE FileChooser backend handled three OpenFile calls, including the folder request, and two SaveFile calls. The KWin trace recorded the KDE chooser importing ArcForge's Wayland parent and requesting modality. Clicking the exposed part of ArcForge left `First.txt` selected and delivered no keyboard focus to ArcForge. Escape returned focus, and Down previewed `Second.txt` without another click. A second Open selected `02-next.zip`.

The folder chooser accepted an empty destination. Extraction review left it empty until the user confirmed extraction through the separate metadata prompt. The destination then held exactly one file, `New-file.txt`, with bytes matching the original ZIP entry. Save As cancellation kept a staged rename in the original workspace. The second Save As produced a readable ZIP with one entry, `Renamed.txt`, whose CRC and uncompressed bytes matched the original entry. Both source ZIPs passed their pre-run SHA-256 checks.

| Capture | Observed behavior |
| --- | --- |
| [01 · KDE Open](debian-13-arm64/01-kde-open.png) | Select `First.txt` in `01-first.zip`, then click Open. The native picker starts in the fixture directory. |
| [02 · Click outside Open](debian-13-arm64/02-kde-parent-click.png) | Click the exposed part of the second archive row. The picker remains above the application. |
| [03 · Keyboard after Escape](debian-13-arm64/03-kde-focus-restored.png) | Press Escape and then Down. The original archive is still open, with `Second.txt` selected and previewed. |
| [05 · Extraction folder](debian-13-arm64/05-kde-folder-chooser.png) | Open `02-next.zip`, choose Extract all, enter an empty destination, and click OK. |
| [07 · Extraction complete](debian-13-arm64/07-extracted.png) | Continue from review, confirm the metadata prompt, and wait for the one-file result. |
| [09 · Save ZIP As](debian-13-arm64/09-kde-save-as.png) | Stage `New-file.txt` → `Renamed.txt` with F2 and Return, then open Save As with Ctrl+Shift+S. |
| [10 · Save As canceled](debian-13-arm64/10-save-as-canceled.png) | Press Escape. The original archive and staged name remain in the workspace. |
| [11 · ZIP copy saved](debian-13-arm64/11-saved-zip.png) | Reopen Save As, enter a new ZIP path, and confirm. ArcForge opens the copy and displays `Renamed.txt`. |

These are 1600 × 1000 desktop captures of Plasma 6.3.6 in Breeze light. KWin Wayland `4:6.3.6-1+deb13u1` used a 1440 × 900 output at scale 1 inside Weston on a 96 dpi Xvfb host. ArcForge and the KDE backend ran on the inner Wayland display. The test used Qt `6.8.2+dfsg-9+deb13u2`, XDG portal `1.20.3+ds-1`, and KDE portal `6.3.5-1` with FileChooser interface version 4. It reused the Ubuntu ARM64 ArcForge binary from the same source revision and built its companion GTK helper on Debian. XTEST and xdotool drove the outer display.

## Source and setup

- The Ubuntu builds used [8fd5f5d](https://github.com/stokaro/arcforge/commit/8fd5f5d435eef8984f023030afa688e856c4005c), Rust 1.100.1, and `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge -p arcforge-alert-gtk` on both architectures. The Debian helper used the same revision and toolchain with `cargo build --locked -p arcforge-alert-gtk`. The binaries ran side by side as in the portable bundle.
- Ubuntu 24.04, nested Mutter `46.2-1ubuntu0.24.04.18`, GTK 4 `4.14.5+ds-0ubuntu0.10` in the helper, XDG portal `1.18.4-1ubuntu2.24.04.3`, and GTK portal `1.15.1-1build2`. Xvfb supplied a 1600 × 1000 capture at 96 dpi. Mutter used a 1440 × 900 logical output at scale 1. ArcForge and the helper ran as Wayland clients with Xwayland disabled. XTEST sent pointer events and xdotool sent keyboard input.
- `01-first.zip` contains three Stored members, `First.txt`, `Second.txt`, and `Third.txt`. `02-next.zip` contains `New-file.txt`. Store the text `ArcForge synthetic fixture: <entry>` with a trailing newline and the ZIP timestamp `2026-01-15 10:30:00` in every member. Both originals passed their pre-run SHA-256 checks after the replay.
