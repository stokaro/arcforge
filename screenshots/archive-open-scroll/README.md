# Scroll position when opening another archive

In the original archive, scroll until `Original-119.txt` is visible. Open the GTK file chooser with Ctrl+O and press Escape. The same part of the list stays visible. Open the chooser again, select `Second.zip`, and press Return. The same window shows the new archive from `Replacement-000`.

1. [Original archive after scrolling](linux-x11/01-scrolled-original.png)
2. [Original scroll position after Escape](linux-x11/02-canceled-open-keeps-position.png)
3. [Replacement archive starting at its first row](linux-x11/03-replacement-starts-at-first-entry.png)

## Linux X11 capture

These unaltered images include the Openbox caption and window controls. They show ArcForge in light appearance on Debian 13 ARM64 at 96 DPI, with a 1600 × 1000 Xvfb display and a 1140 × 720 client area. The bundle from [CI run 47282431384](https://github.com/stokaro/arcforge/actions/runs/47282431384) reports clean source commit `58e68524a35418985972eff9d7ad2db32aa6b23c`. Its source tree matches PR head `d2a97724`. [Evidence summary](linux-x11/replay.json)

The native caption and menu remain visible, the three pane widths stay steady, and the archive title and path bar change together. Name, Modified, Size, Kind, and Ratio are readable at this width. The name column shortens `Replacement-000.txt` while leaving the first entry recognizable. The inspector shows Archive Info throughout because neither archive has a selected row. The Outline row pixels in the first two frames are identical with the scrollbar outside the compared region.

The [replay script](../../scripts/check_x11_archive_open_scroll.py) generates two synthetic ZIPs of 120 files each, uses XTEST to scroll and operate the owned GTK 4.18.6 chooser, and compares both archives' bytes before and after the replay. Run it as a disposable user in an isolated English X11 desktop with Openbox, session D-Bus, the bundled GTK helper, Python 3, xdotool, xprop, ImageMagick, and Tesseract English data. Set the display to 1600 × 1000 at 96 DPI and pass the unpacked executable, a new output directory, and the source revision.

```sh
export XDG_SESSION_TYPE=x11 XDG_CURRENT_DESKTOP=OPENBOX LC_ALL=C.UTF-8
export LIBGL_ALWAYS_SOFTWARE=1 OMP_THREAD_LIMIT=1
xvfb-run -a -s '-screen 0 1600x1000x24 -dpi 96 -nolisten tcp' \
    dbus-run-session -- sh -ec '
        openbox &
        wm=$!
        trap "kill $wm 2>/dev/null || true" EXIT
        for attempt in $(seq 1 50); do
            if xprop -root _NET_SUPPORTING_WM_CHECK | grep -q "window id"; then break; fi
            sleep .1
        done
        xprop -root _NET_SUPPORTING_WM_CHECK | grep -q "window id"
        python3 scripts/check_x11_archive_open_scroll.py "$1" "$2" --source "$3"
    ' sh /path/to/arcforge /path/to/new-output 58e68524a35418985972eff9d7ad2db32aa6b23c
```

## Windows Server 2025 x64

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47314995276)
ran on Windows Server 2025 x64 (build 26100), at 96 DPI, in light
appearance. It used the verified native package from
[PR CI](https://github.com/stokaro/arcforge/actions/runs/47309375347),
whose clean build commit was `36affc7cb078b0c0bbf37e2cdc17169a99440b6c`
and tree `17c6efcbbf3d8ff6b02ce1ba81e04d7735353471`.

Win32 input scrolled the Outline and clicked Open, Cancel in the owned
picker, then Open again in the same window. Row 25 stayed at the same
screen-relative offset after Cancel. After choosing `Second.zip`, row
zero returned to the top at its original offset. The fixtures kept their
original bytes.

| Original capture | Scene |
| --- | --- |
| [Owned native picker](windows-server-2025-x64/02-open-picker-before-cancel.png) | The visible native Cancel button receives the pointer click. |
| [Original archive after Cancel](windows-server-2025-x64/03-cancel-keeps-position.png) | The original caption and scrolled entries remain visible. |
| [Replacement archive](windows-server-2025-x64/05-replacement-starts-at-first-entry.png) | The caption and path bar display the replacement archive and the Outline starts at entry zero. |

[Input trace](windows-server-2025-x64/replay.json) ·
[Original artifact](https://github.com/stokaro/arcforge/actions/runs/47314995276/artifacts/15831360363)

The composed workspace shows the native caption, command strip, and
Inspector. At this compact width the trailing column is partially visible,
and the far right of the workspace is clipped by the runner's desktop.

On the same packaged build, the direct IDCANCEL message closed the first
picker and kept the scroll position, but the next toolbar click did not
produce a visible picker. The pointer variant closed and reopened the picker
in the same scene. The [CI replay](../../scripts/check_windows_archive_open_scroll.ps1)
now clicks the verified native Cancel button. The diagnostic
[workflow](https://github.com/stokaro/arcforge/blob/21a16b81838da12cdf420b034d488c8ae39cd55a/.github/workflows/windows-open-scroll-reentry-probe.yml)
runs both variants on temporary interactive desktops and restores the
original desktop.

## macOS 26 ARM64

The [native AppKit replay](https://github.com/stokaro/arcforge/actions/runs/47316616216)
ran on macOS 26.7.2 ARM64 (build `25G332`) with a 1024 × 768 display.
It used the same clean build commit `36affc7c` as the Windows replay
and exercised a 900 × 540 pt window in light appearance. The two
original captures are 900 × 540 px and include the actual AppKit title
bar and toolbar.

Quartz wheel input scrolled the Outline to entry 54. Command-O opened
the owned file chooser and Escape preserved entry 54 at its observed
position. Command-O opened the chooser again. After navigating to
`Second.zip` and confirming it, AppKit returned to the same window and
entry zero appeared at the original top offset. Both synthetic archives
retained their bytes.

| Original capture | Scene |
| --- | --- |
| [After Escape](macos-26-arm64/03-cancel-keeps-position.png) | Original ZIP and scrolled entries, with the Inspector still showing Archive Info. |
| [After replacement](macos-26-arm64/04-replacement-starts-at-first-entry.png) | The title and path bar show the replacement ZIP. Entry zero starts above the remaining rows. |

[AppKit input trace](macos-26-arm64/replay.json) ·
[Pinned workflow](https://github.com/stokaro/arcforge/blob/f98ae7f992122a71ba362a7ab5817dcd8bff1484/.github/workflows/macos-open-scroll-probe.yml)

The narrow Outline shows Name and Modified. The Files pane, command strip,
and Inspector remain visible in both scenes. GNOME Wayland, Plasma
Wayland, Windows ARM64, and other scale settings remain open.

## macOS Retina with a selected file

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47855907800)
used the clean ARM64 package from the
[build at `77c4f90f`](https://github.com/stokaro/arcforge/actions/runs/47843362081).
The hosted macOS 26.7.2 session (25G332) used a 1480 × 960 point display
with a measured 2× backing scale. The original composed captures measure
1800 × 1320 pixels for the 900 × 660 point archive window and 1560 × 1144
pixels for the separate Preview window.

| State | Light | Dark |
| --- | --- | --- |
| `Original.zip` scrolled, `entry-119.txt` selected | [Window](macos-retina/light/01-original.png) | [Window](macos-retina/dark/01-original.png) |
| Open canceled with Escape, same file and preview | [Window](macos-retina/light/02-after-cancel.png) | [Window](macos-retina/dark/02-after-cancel.png) |
| `Second.zip` opened, row zero visible and selection cleared | [Window](macos-retina/light/03-replacement.png) | [Window](macos-retina/dark/03-replacement.png) |
| Detached Preview shows the new archive's `entry-000.txt` | [Preview](macos-retina/light/04-replacement-preview.png) | [Preview](macos-retina/dark/04-replacement-preview.png) |

The [pinned workflow](https://github.com/stokaro/arcforge/blob/2660508a1cc42f418ffcfaa5e1b8ce73a6aa8444/.github/workflows/macos-document-switch-474.yml)
creates two stored ZIPs with 120 and 160 text entries. The
[Quartz and AppKit driver](https://github.com/stokaro/arcforge/blob/2660508a1cc42f418ffcfaa5e1b8ce73a6aa8444/scripts/check_macos_document_switch.swift)
starts with an empty selection and presses Up to select the last entry.
Before and after canceling the owned Open panel, the first visible archive
row measured by Accessibility stayed at index 94 with the same vertical
position. Space reopened the selected file. Command+A and Command+C copied
its exact payload, and Escape returned focus to the same archive window.

The second Open replaced the archive in the same window and returned row zero
to its original position. Archive Info appeared before selecting with Down.
The detached Preview then copied the replacement archive's exact file text.
Both ZIP files stayed byte-identical. The replay records describe the checked
positions and original frames. [Light](macos-retina/light/replay.json) ·
[Dark](macos-retina/dark/replay.json)

### Retina replay after the AppKit appearance fix

The same Quartz and Accessibility sequence passed in Light and Dark on
hosted macOS 26.7.2 ARM64 (25G332). The 900 × 660 pt archive window ran
at a measured backing scale of 2. The original frames include AppKit chrome.
Both jobs used the clean `67cb3452` package, which has the same application,
workspace dependencies, and packaging sources as the AppKit fix in #632.
[Package build](https://github.com/stokaro/arcforge/actions/runs/48032399631) ·
[Replay workflow](https://github.com/stokaro/arcforge/blob/4abaeb9f4b4db528a73816f329381cade18c5f06/.github/workflows/macos-document-switch-474.yml) ·
[Native jobs](https://github.com/stokaro/arcforge/actions/runs/48036532577)

| State | Light | Dark |
| --- | --- | --- |
| Escape retains row 94 at the same offset and `entry-119.txt` selected | [Window](macos-retina-appkit-appearance/light/03-cancel-keeps-position.png) | [Window](macos-retina-appkit-appearance/dark/03-cancel-keeps-position.png) |
| Opening `Second.zip` restores row zero and clears selection | [Window](macos-retina-appkit-appearance/light/05-replacement-starts-at-first-entry.png) | [Window](macos-retina-appkit-appearance/dark/05-replacement-starts-at-first-entry.png) |
| Preview displays and copies the new entry's exact payload | [Window](macos-retina-appkit-appearance/light/06-replacement-preview.png) | [Window](macos-retina-appkit-appearance/dark/06-replacement-preview.png) |
| Native input results | [Replay](macos-retina-appkit-appearance/light/replay.json) | [Replay](macos-retina-appkit-appearance/dark/replay.json) |

Escape from each Preview returned keyboard focus to the same archive window.
Both ZIP fixtures remained byte-identical.
