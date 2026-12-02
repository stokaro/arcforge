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

## Source and setup

- Both architectures built ArcForge and the GTK helper from [8fd5f5d](https://github.com/stokaro/arcforge/commit/8fd5f5d435eef8984f023030afa688e856c4005c) with Rust 1.100.1 and `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge -p arcforge-alert-gtk`. The binaries ran side by side as in the portable bundle.
- Ubuntu 24.04, nested Mutter `46.2-1ubuntu0.24.04.18`, GTK 4 `4.14.5+ds-0ubuntu0.10` in the helper, XDG portal `1.18.4-1ubuntu2.24.04.3`, and GTK portal `1.15.1-1build2`. Xvfb supplied a 1600 × 1000 capture at 96 dpi. Mutter used a 1440 × 900 logical output at scale 1. ArcForge and the helper ran as Wayland clients with Xwayland disabled. XTEST sent pointer events and xdotool sent keyboard input.
- `01-first.zip` contains three Stored members, `First.txt`, `Second.txt`, and `Third.txt`. `02-next.zip` contains `New-file.txt`. Store the text `ArcForge synthetic fixture: <entry>` with a trailing newline and the ZIP timestamp `2026-01-15 10:30:00` in every member. Both originals passed their pre-run SHA-256 checks after the replay.
- Native replay here covers Wayland Open, fallback folder dismissal, fallback CSV Save, and X11 fallback ownership and dismissal. The changed client still needs interaction evidence against the KDE portal.
