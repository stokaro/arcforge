# Export the current view or selection

The workflow uses an original four-entry ZIP. Generate it with
`python3 fixture.py create Scoped.zip`. Its source order differs from
the Name column's ascending order. Three filenames start with Guide and
contain accented or Japanese text. One also contains a comma.

1. Open Scoped.zip, use Search to filter for Guide, and leave the three
   matching entries unselected. Open File → Export listing. Selection
   is disabled while Current view is available.
2. Open Current view → Text. The system Save chooser offers
   `Scoped current view listing.txt`. Press Escape, verify that the
   workspace receives focus and no file appears, then retry with the pointer.
   Save the Text and CSV reports.
3. Choose `Guide 02 日本語.txt` from the filtered list. Open
   File → Export listing → Selection → CSV. Cancel and retry, then save
   both CSV and Text.
4. Run `python3 fixture.py verify original.zip output-folder` on the
   captured output and replay report. Both current-view files contain
   three rows in Name-column order. Both selection files contain only
   the Japanese filename. The manifest retains the scope and Guide
   filter. The readback compares path text to the source ZIP directory.
   Each replay separately compares the source ZIP bytes before and after.

## Original desktop captures

| Session | Scale and source | Capture |
| --- | --- | --- |
| Windows Server 2025 x64 light | 900 × 660 client pixels at 96 DPI, clean main `4a6142b5` | [Three-level native Selection menu](windows-server-2025-x64/light/01-selection-menu.png) |
| Windows 11 ARM64 light and dark | 900 × 660 client pixels at 96 DPI, clean main `4a6142b5` | [Current view and disabled Selection in dark](windows-11-arm64/dark/01-current-view-menu.png) |
| GNOME Shell 46 Wayland on Ubuntu 24.04 ARM64, light and dark | 900 × 660 client points at 1×, clean main `4a6142b5` | [Selection saved in light](gnome-wayland-arm64/light/01-selection-complete.png) · [Current view in dark](gnome-wayland-arm64/dark/01-current-view-menu.png) |
| KWin 6.3.6 Wayland on Debian 13 x64, light and dark | 900 × 660 client points at 1×, CI bundle `8eeb16b3`, product tree matching `4a6142b5` | [Selection saved in light](kwin-wayland-x64/light/01-selection-complete.png) · [Save dialog in dark](kwin-wayland-x64/dark/01-selection-picker.png) |
| Plasma Shell and KWin 6.6.7 Wayland on Ubuntu 26.04.1 x64, Breeze Light and Dark | 900 × 660 client points at 1×, clean [CJK candidate `306b7ee0`](https://github.com/stokaro/arcforge/pull/537/commits/306b7ee07dfeda131289578ff3d264f7610617ad) | [Current view menu](plasma-wayland-x64/light/01-current-view-menu.png) · [KDE Save in light](plasma-wayland-x64/light/02-selection-picker.png) · [KDE Save in dark](plasma-wayland-x64/dark/02-selection-picker.png) · [Selection saved](plasma-wayland-x64/light/03-selection-complete.png) |

The Windows frames include the caption and native Win32 menu. The Linux
frames are full 1600 × 1000 compositor captures with the Wayland window
and its caption. GNOME used the GTK portal Save dialog. KWin supplied
the server decoration. The test container could start KWin but
rejected Plasma Shell's memory-protection operation. The KDE portal
returned AccessDenied on SaveFile and ArcForge used its GTK system chooser
fallback.

## Plasma Shell and KDE FileChooser

The Ubuntu VM ran Plasma Shell on a nested KWin Wayland output at
1440 × 900 and 60 Hz. The original 1600 × 1000 captures include the KWin
caption, the Plasma panel, and the unused right and bottom margins of the
outer X11 display. ArcForge and the KDE chooser switched to dark in the
dark replay. The native captions remained light in that session.

The runner built the clean #537 candidate with
`cargo build --locked --target x86_64-unknown-linux-gnu -p arcforge`.
The xdg-desktop-portal frontend was 1.21.1, the KDE backend was 6.6.7,
and the FileChooser interface reported version 4. In each theme the bus
recorded six calls to the KDE backend, four accepted saves, and two
cancellations. The replay matched the focused Save filename to the KDE
backend process. Escape returned focus without writing an output, and
the pointer retry reopened the same chooser. Readback validated all
eight TXT and CSV files, and both replay archives remained byte-identical.
[Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47532356168/job/145712144510) ·
[Capture driver](https://github.com/stokaro/arcforge/blob/b8095d92e92a5b3aff8ab63e0aa9df3f30a52b3f/scripts/run_plasma_scoped_portal.sh)

## CJK filename rendering

The Japanese characters appear as boxes on the Windows Server x64, GNOME
and KWin frames. On Debian, Fontconfig selected the installed Noto Sans
CJK JP. ArcForge still showed boxes in the table, Inspector and path bar.
Both exported formats retained all three characters. [Display gap #534](https://github.com/stokaro/arcforge/issues/534)

The newer Plasma run includes the #537 font fallback. Its selected file
shows `日本語` in the outline, Inspector title, and bottom path bar.

[Measured results](replays.json) ·
[Windows native replay](https://github.com/stokaro/arcforge/actions/runs/47525355021) ·
[GNOME Wayland replay](https://github.com/stokaro/arcforge/actions/runs/47525147579) ·
[Linux CI bundle](https://github.com/stokaro/arcforge/actions/runs/47522812628/artifacts/15935375162) ·
[KWin session and replay driver](https://github.com/stokaro/arcforge/tree/a7e75a74b5b624276258cb5e82330d9f9a2b0b28/scripts)
