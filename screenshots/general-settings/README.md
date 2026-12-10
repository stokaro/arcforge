# General Settings on native desktops

These runs used the verified development bundle from
[`77c4f90f`](https://github.com/stokaro/arcforge/commit/77c4f90f68252c473c5475193300f390337344fa).
Each launch used a fresh portable profile and a synthetic ZIP with
`Guide.txt`, a legacy name containing byte `0x9B`, and `ZFolder/Child.txt`.

1. Open Settings with Ctrl+, and select General. Open its filename
   fallback control and choose **CP850 (DOS Latin-1)**. The archive review
   shows the exact proposal `Legacy-Søren.txt`. Cancel the review.
2. Open Settings again. **Automatic** is still selected. Open
   **Command availability** and verify that the catalog opens.
3. Choose **Reset Workspace Settings**. Press Escape in the native
   confirmation and confirm that the original archive regains focus and
   the profile still sorts folders first.
4. Open Reset again and confirm. The saved appearance and folders-first
   keys are removed, an unknown profile key survives, and the archive
   settles in ascending name order. The source ZIP retains its bytes.

## GNOME Shell 46 Wayland at 200%

ARM64 Ubuntu 24.04.5 ran a nested GNOME Shell session and the native GTK
alert helper. The 3000 × 1940 original composed frames include the desktop
and window controls. Light and Dark both passed. The driver verified
Settings and archive focus through Wayland, queried the review via AT-SPI,
and identified the GTK confirmation by its process and visible controls.

| Appearance | Filename proposal | Native Reset | Report |
| --- | --- | --- | --- |
| Light | [CP850](gnome-wayland-arm64/light-02-filename-review.png) | [Confirmation](gnome-wayland-arm64/light-04-reset-confirmation.png) | [JSON](gnome-wayland-arm64/light-replay.json) |
| Dark | [CP850](gnome-wayland-arm64/dark-02-filename-review.png) | [Confirmation](gnome-wayland-arm64/dark-04-reset-confirmation.png) | [JSON](gnome-wayland-arm64/dark-replay.json) |

[GNOME native replay and original captures](https://github.com/stokaro/arcforge/actions/runs/47926583274/artifacts/16109015053)

## Plasma 6.6.7 Wayland at 100%

Ubuntu 26.04.1 x64 ran nested Plasma Shell and KWin. The bundle used its
GTK alert helper for both Reset confirmations. Light and Dark both ran
the same steps, including Escape, profile persistence, confirmed Reset,
and return of focus to the unchanged archive. The original 1600 × 1000
composed frames include the Plasma desktop and native window chrome.

| Appearance | Filename proposal | Native Reset | Report |
| --- | --- | --- | --- |
| Light | [CP850](plasma-wayland-x64/light-02-filename-review.png) | [Confirmation](plasma-wayland-x64/light-04-reset-confirmation.png) | [JSON](plasma-wayland-x64/light-replay.json) |
| Dark | [CP850](plasma-wayland-x64/dark-02-filename-review.png) | [Confirmation](plasma-wayland-x64/dark-04-reset-confirmation.png) | [JSON](plasma-wayland-x64/dark-replay.json) |

[Plasma native replay and original captures](https://github.com/stokaro/arcforge/actions/runs/47932012069/artifacts/16111090354)

## Windows General Settings and Task Dialog

These Windows frames predate the native dialogs and show the earlier
Settings and catalog windows drawn by ArcForge. Windows now uses an
owned Win32 [Settings dialog](../windows-native-settings/README.md) and
[Command availability dialog](../command-availability/README.md) (#166).
The reset confirmation below was already a Task Dialog.

Windows Server 2025 x64 and Windows 11 ARM64 passed in Light at 96 DPI.
The review captures are original 902 × 661 composed archive windows.
The 352 × 179 native dialog captures show Cancel focused by default and
Reset Settings focused after Shift+Tab. The replay confirmed with Return
and checked both the reordered archive rows and the isolated profile.
Windows UI Automation inspected the proposal and reset instruction.
The archive returned to focus after both Cancel and Reset.

| Session | Review | Reset confirmation | Report |
| --- | --- | --- | --- |
| Windows Server 2025 x64 | [CP850](windows-x64/02-filename-review.png) | [Cancel focused](windows-x64/04-reset-confirmation.png) · [Reset focused](windows-x64/04b-reset-focused.png) | [JSON](windows-x64/replay.json) · [Artifact](https://github.com/stokaro/arcforge/actions/runs/47929926219/artifacts/16108856794) |
| Windows 11 ARM64 | [CP850](windows-arm64/02-filename-review.png) | [Cancel focused](windows-arm64/04-reset-confirmation.png) · [Reset focused](windows-arm64/04b-reset-focused.png) | [JSON](windows-arm64/replay.json) · [Artifact](https://github.com/stokaro/arcforge/actions/runs/47929926219/artifacts/16110170013) |

## Windows catalog baseline

On Windows Server 2025 x64 at 96 DPI, the app opened Command availability
over a 900 × 660 archive client. The catalog covered the caption,
continued below the window, and remained visible after the close control
was clicked. The same replay had already exercised the CP850 proposal,
Cancel, and restoration of the Automatic choice. The screenshot records
the catalog defect.

[Composed baseline](windows-x64-baseline/03-command-availability.png) ·
[Replay report](windows-x64-baseline/replay.json) ·
[Windows baseline run](https://github.com/stokaro/arcforge/actions/runs/47926329639)

In the later Reset replays, the catalog could be closed using the
accessibility action. Its dimensions and placement retained the defect.

## Scrollable command catalog on native desktops

The follow-up replays used the checked [CI package at `2c57d9c6`](https://github.com/stokaro/arcforge/commit/2c57d9c6ebb686ae73f7a8b612accb85abf8bd34)
with the same synthetic archive as the General Settings tests. **Command
Availability** opened in a separately focused window. Windows used a native
wheel event. The Wayland replays dragged the vertical scrollbar with the
system pointer. Each checked the final **hash** command and its SHA-256
description, then verified that Escape closed the window and restored focus
to the original archive. Both Windows replays repeated the focus check with
Alt+F4. The source ZIP stayed byte-identical.

| Desktop | First commands | Final commands | Report |
| --- | --- | --- | --- |
| Windows Server 2025 x64 at 96 DPI, Light | [Start](command-availability/windows-x64/06-catalog-top.png) | [Bottom](command-availability/windows-x64/07-catalog-bottom.png) | [JSON](command-availability/windows-x64/replay.json) |
| Windows 11 ARM64 at 96 DPI, Light | [Start](command-availability/windows-arm64/06-catalog-top.png) | [Bottom](command-availability/windows-arm64/07-catalog-bottom.png) | [JSON](command-availability/windows-arm64/replay.json) |
| Plasma 6.6.7 Wayland at 100%, Light | [Start](command-availability/plasma-light/03-command-availability.png) | [Bottom](command-availability/plasma-light/03b-command-availability-bottom.png) | [JSON](command-availability/plasma-light/replay.json) |
| Plasma 6.6.7 Wayland at 100%, Dark | [Start](command-availability/plasma-dark/03-command-availability.png) | [Bottom](command-availability/plasma-dark/03b-command-availability-bottom.png) | [JSON](command-availability/plasma-dark/replay.json) |
| GNOME Shell 46 Wayland at 200%, Light | [Start](command-availability/gnome-light/03-command-availability.png) | [Bottom](command-availability/gnome-light/03b-command-availability-bottom.png) | [JSON](command-availability/gnome-light/replay.json) |
| GNOME Shell 46 Wayland at 200%, Dark | [Start](command-availability/gnome-dark/03-command-availability.png) | [Bottom](command-availability/gnome-dark/03b-command-availability-bottom.png) | [JSON](command-availability/gnome-dark/replay.json) |

Windows captures measure 642 × 488 pixels and include the native caption.
Plasma captures are 1600 × 1000 pixels and GNOME captures are 3000 × 1940
pixels, both with the desktop and composed window chrome.
[Windows jobs](https://github.com/stokaro/arcforge/actions/runs/47938045422/attempts/2) ·
[Plasma replay](https://github.com/stokaro/arcforge/actions/runs/47941542539/job/147056061452) ·
[GNOME replay](https://github.com/stokaro/arcforge/actions/runs/47943232831)

To replay manually, open General Settings on the synthetic archive, choose
**Command Availability**, scroll from **version** to **hash**, and press
Escape. The [Windows driver](https://github.com/stokaro/arcforge/blob/4c88dc50/scripts/check_windows_general_settings.ps1)
sends a wheel event to the separate window. The [Plasma driver](https://github.com/stokaro/arcforge/blob/d249a50f/scripts/probe_wayland_general_settings.py)
and [GNOME driver](https://github.com/stokaro/arcforge/blob/2bbf282f/scripts/probe_wayland_general_settings.py)
locate the narrow grip in composed pixels and drag it using the test
session's system pointer. On GNOME at 2×, sample the grip away from the
composed cursor and approach an idle grip from its content side. The thumb
widens toward the content as the pointer approaches it.
