# Pinned folder status in Files

A sidebar row keeps the folder name and fits the status within the visible pane. The status uses the smaller sidebar type size. When the message is too long, it ends with an ellipsis. Very narrow panes give the space to the folder name. The row tooltip retains the full status.

## macOS 26 ARM64

[Checking](macos/01-checking.png) · [Unavailable location](macos/02-unavailable.png) · [Replay](macos/replay.json) · [Native run](https://github.com/stokaro/arcforge/actions/runs/47578163304/job/145856242985)

The 1024 × 674-pixel AppKit captures on macOS 26.7.2 show the same 180-point Files pane before and after the background check. **Checking…** fits next to both names. When Atlas is found to be unavailable, its longer status ends with an ellipsis and leaves the name visible. The test launched ArcForge with two saved synthetic pins, one existing and one absent, and sampled the rendered window until the observation changed. The ZIP remained byte-identical. The product source was `9d9447a92d28a51d8da782acfbda4c131a339d29`.

## Windows Server 2025 x64

[Checking](windows/00-checking.png) · [Unavailable location](windows/01-unavailable.png) · [Measured replay](windows/replay.json) · [Native run](https://github.com/stokaro/arcforge/actions/runs/47578491805/job/145857271595)

The 902 × 601-pixel capture shows the composed window and system window controls at 96 DPI in light appearance. In a 220-point Files pane, the full **Location is unavailable** status fits next to **Atlas**. The replay pinned the synthetic folder through the Win32 context menu, moved it aside temporarily after the pin had been saved, reopened ArcForge, and restored the folder. Both marker files and the ZIP remained byte-identical. The product source was `9d9447a92d28a51d8da782acfbda4c131a339d29`.

## GNOME Wayland ARM64

[Checking](gnome/01-checking.png) · [Unavailable location](gnome/05-unavailable.png) · [Measured replay](gnome/replay.json) · [Native run](https://github.com/stokaro/arcforge/actions/runs/47578935426/job/145858686436)

GNOME Shell 46 on Ubuntu 24.04 at 1×. The 1600 × 1000-pixel composed image includes the application window and the margin of the outer test display. In the 220-point Files pane, the status ends with an ellipsis and leaves **Atlas** legible. The replay read the status from the rendered row, restored the temporary folder, and checked both marker files and the ZIP byte for byte. It used the same product source as Windows.

## KDE Plasma Wayland x64

[Checking](plasma/01-checking.png) · [Unavailable location](plasma/05-unavailable.png) · [Measured replay](plasma/replay.json) · [Native run](https://github.com/stokaro/arcforge/actions/runs/47578935510/job/145858686615)

Plasma and KWin 6.6.7 ran with Breeze Light on Ubuntu 26.04 at 1×. The 1600 × 1000-pixel composed image includes the native window controls and the outer test display margin. The unavailable Atlas row fits the same 220-point Files pane, with the longer status shortened using an ellipsis. The replay restored the temporary folder and verified that its contents and the ZIP were unchanged. It used the same product source as Windows.

## Observing the brief check

The Windows, GNOME, and Plasma startup captures use diagnostic revision [`20f496f1`](https://github.com/stokaro/arcforge/commit/20f496f1ebe3b5d8b1ed77586f0ad2c966d1c566). Its build applies a small observer gate outside the product branch. The gate holds the background check for the test pin until the observer samples the actual window, then releases it. ArcForge runs the ordinary observation and reports that Atlas is unavailable. The row painter and the status it receives are the same as in the product. Downloads can still show **Loading…** in these startup frames while the worker is held. The earlier unavailable-state frames and the macOS checking frame use the unchanged product build.

[Windows checking replay](windows/checking-replay.json) · [Run](https://github.com/stokaro/arcforge/actions/runs/47579745676/job/145861237901)

[GNOME checking replay](gnome/checking-replay.json) · [Run](https://github.com/stokaro/arcforge/actions/runs/47579745640/job/145861237630)

[Plasma checking replay](plasma/checking-replay.json) · [Run](https://github.com/stokaro/arcforge/actions/runs/47579745634/job/145861237778)

## Reproduce

Pin a temporary folder inside a disposable test directory. Close ArcForge, move the temporary folder aside, and reopen ArcForge with the same profile. Check the folder name and the unavailable status with Files at 220 points. Reduce the width until the status ends with an ellipsis, then reduce it further until the name takes the available space. Restore the temporary folder to its original location.

The paint regression covers both **Checking…** and **Location is unavailable** in a 170-point Files pane with horizontally overflowing content.

## Recover a pinned folder after permission denial

The replay opens `Access replay.zip` and pins another folder with `Before.zip`.
It removes permission to list only that synthetic folder. A filesystem call
under the replay user confirms that access is denied. **Refresh Folder** clears
the cached row and exposes the permission error. The replay replaces the
folder's entry with `After.zip` while directory listing is still denied.

After restoring access, the replay waits through multiple directory watcher
polls while the error remains and neither archive is listed. It then invokes
**Refresh Folder** again. The error clears and only `After.zip` appears. The
same open archive remains focused, and the bytes of all three ZIPs match
those from before the replay. On Windows the denial uses a temporary NTFS
ACL on the fixture directory. On Linux the fixture loses its read mode bit.
The original permissions are restored after each run.

Both replays verified the checksum and source revision of the [packaged main
build](https://github.com/stokaro/arcforge/actions/runs/49383728138) at
`194b69f10fe0f8dc6b2cb1d9c12881199aa0eb49`. The Windows captures show the
composed native window at 902 × 661 px. GNOME Shell 46.0 on Ubuntu 24.04.5 and
Plasma 6.6.7 on Ubuntu 26.04.1 use original 1600 × 1000 Wayland desktop frames
at 1×. All captures use Light appearance. The Linux notice clips its trailing
OS error code in the pane. The report retains the full accessible text.

| Desktop | Cached list | Denied | Restored list | Report |
| --- | --- | --- | --- | --- |
| Windows Server 2025 x64, build 26100 | [Frame](permission-recovery/windows-x64/01-cached-before.png) | [Frame](permission-recovery/windows-x64/02-access-denied.png) | [Frame](permission-recovery/windows-x64/04-refreshed-listing.png) | [Result](permission-recovery/windows-x64/replay.json) |
| Windows 11 ARM64, build 26200 | [Frame](permission-recovery/windows-arm64/01-cached-before.png) | [Frame](permission-recovery/windows-arm64/02-access-denied.png) | [Frame](permission-recovery/windows-arm64/04-refreshed-listing.png) | [Result](permission-recovery/windows-arm64/replay.json) |
| GNOME Wayland x64 | [Frame](permission-recovery/gnome/01-cached-before.png) | [Frame](permission-recovery/gnome/02-access-denied.png) | [Frame](permission-recovery/gnome/04-refreshed-listing.png) | [Result](permission-recovery/gnome/replay.json) |
| Plasma Wayland x64 | [Frame](permission-recovery/plasma/01-cached-before.png) | [Frame](permission-recovery/plasma/02-access-denied.png) | [Frame](permission-recovery/plasma/04-refreshed-listing.png) | [Result](permission-recovery/plasma/replay.json) |

Use [`run_linux_desktop_replay.sh`](../../scripts/run_linux_desktop_replay.sh)
with [`check_wayland_files_access.py`](../../scripts/check_wayland_files_access.py)
on a disposable Wayland desktop. On an interactive GitHub-hosted Windows
runner use [`run_windows_native_desktop.ps1`](../../scripts/run_windows_native_desktop.ps1)
with `-Check FilesAccess` and the corresponding packaged executable. The
Windows driver opens the native menu with Shift+F10 and activates the highlighted
**Refresh folder** with Enter. The Linux driver uses the Files row menu by pointer.

The Windows [x64 menu frame](permission-recovery/windows-x64/03-refresh-command.png)
and [ARM64 menu frame](permission-recovery/windows-arm64/03-refresh-command.png)
show the highlighted command. Native artifacts include the complete replays.
[GNOME](https://github.com/stokaro/arcforge/actions/runs/49416550293/artifacts/16821905522) ·
[Plasma](https://github.com/stokaro/arcforge/actions/runs/49418186223/artifacts/16821702575) ·
[Windows x64](https://github.com/stokaro/arcforge/actions/runs/49417687509/artifacts/16820357489) ·
[Windows ARM64](https://github.com/stokaro/arcforge/actions/runs/49417687509/artifacts/16820352946)
