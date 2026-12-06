# Archive rectangle selection on native desktops

[#334](https://github.com/stokaro/arcforge/issues/334) and [#180](https://github.com/stokaro/arcforge/issues/180) cover native desktop input. These scenes launch ordinary ArcForge builds and deliver pointer events through each window system. The Linux PNGs show the complete X11 display with the composited window and its native title bar. The macOS and Windows frames show the application window and its native chrome.

## Build and fixture

The [Linux x64 bundle from CI](https://github.com/stokaro/arcforge/actions/runs/46791940806) identifies source commit `8f2137a718523951e8729aaf91d98ac3134b57de`. Its tree `1974d94e5630c8426426319e78f748c94d6fe3cb` matches [#335](https://github.com/stokaro/arcforge/pull/335) at `7fb67ea45119ed22d4a315fcf5ff73f9d48ce2b1`. Start `arcforge marquee-demo.zip` in a clean desktop session. Create the fixture with Python 3 and zlib.

```python
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

with ZipFile("marquee-demo.zip", "w", compression=ZIP_DEFLATED) as archive:
    for number in range(1, 181):
        entry = ZipInfo(f"Note {number:03}.txt", (2026, 1, 15, 10, 30, 0))
        archive.writestr(
            entry,
            f"ArcForge selection fixture, entry {number}.\n",
            compress_type=ZIP_DEFLATED,
        )
```

The fixture used here has SHA-256 `5c1034c4c8e08ac32891404a5a412722e8d58ca7fa1d1174721bef5d6d5fde3f`. The test uses Outline at the default row size, with the Files and Inspector panes open. The archive has 180 entries, and at most 23 rows fit in the viewport at any one time.

## GNOME 46 on X11

Ubuntu 24.04.5 x86-64, GNOME Shell `46.0-0ubuntu6~24.04.18`, Mutter `46.2-1ubuntu0.24.04.18`, Xvfb `21.1.12`, 1600 × 1000 pixels at 1× in the light appearance, with a 1280 × 800 ArcForge client window. The disposable container ran an isolated system D-Bus and logind, then `gnome-session --session=gnome-dummy --disable-acceleration-check` and `gnome-shell --x11 --replace` on the Xvfb display. ArcForge was the active X11 window. The shell's session manager and system bus were required for compositor startup.

| Input and state | Result |
| --- | --- |
| Press in the white space after the first filename and drag down | [17 selected](gnome-x11/02-drag-in-list.png). The drag started inside a populated row. |
| Hold the pressed pointer at the bottom of the list | [40 selected](gnome-x11/03-at-list-edge.png) on the first downward autoscroll. |
| Move below the window while still holding the button | [70 selected](gnome-x11/04-outside-window.png). Scrolling and selection continued outside. |
| Release below the window and wait | [73 selected](gnome-x11/05-after-release.png). A later capture had zero changed pixels inside the ArcForge frame. |
| Start near the bottom, drag up, and move above the window with the button held | [51 selected](gnome-x11/08-outside-top.png). Earlier rows scrolled into the viewport. |
| Release above the window | [55 selected](gnome-x11/09-upward-release.png). |

With the GNOME client origin at `(159, 91)`, use `xdotool mousemove 542 248 mousedown 1`, then move to `(686, 700)`, `(686, 853)`, and `(686, 949)` while holding the button. Hold the pointer at the list edge for about two seconds before moving below the window, then release with `xdotool mouseup 1`. For the upward drag start at `(542, 833)` in the scrolled viewport, move to `(686, 242)`, then `(686, 40)`, and release. Use the same positions relative to the table and desktop if the window sits elsewhere. Capture with `import -window root` while the button is held and again after release.

## KDE KWin 6 on X11

Debian 13 x86-64, KWin `6.3.6-1+deb13u1`, Xvfb `21.1.16`, 1600 × 1000 pixels at 1× in the light appearance, with a 1280 × 800 ArcForge client window. The fixture and binary are the same as for GNOME. The isolated session ran `kwin_x11 --replace`, with the application active and receiving XTEST input. Plasma Shell failed to start because its ELF loader could not apply the libc memory protection. These frames establish behavior under the KWin window manager.

| Input and state | Result |
| --- | --- |
| Press inside the populated first row after the filename and drag down | [17 selected](kwin-x11/02-drag-in-list.png). |
| Hold at the bottom of the list and move below the window | [40 selected at the list edge](kwin-x11/03-at-list-edge.png) and [70 below the window](kwin-x11/04-outside-window.png). |
| Release below the window and wait | [73 selected](kwin-x11/05-after-release.png). A capture two seconds later had zero changed pixels inside the ArcForge frame. |
| Drag from the bottom of the scrolled list to above the window, then release | [57 selected with the button held](kwin-x11/08-outside-top.png) and [60 after release](kwin-x11/09-upward-release.png). |

With the KWin client origin at `(160, 113)`, press at `(542, 268)` and move to `(686, 723)`, `(686, 875)`, then `(686, 967)` before release. For the upward drag start at `(542, 856)`, move to `(686, 261)`, then `(686, 40)`, and release.

The window captions and menu labels remain legible above the command bar on both desktops. File names and metadata remain legible in the active selection, and the inspector stays on archive info for the multi-selection. The app retained window focus during the drag. The KDE title bar uses the generic X11 application icon in this session.

## Windows Server 2025 x64

The [native CI run](https://github.com/stokaro/arcforge/actions/runs/46801590670) opened a separate 100-entry `marquee-demo.zip` from `scripts/generate_ui_fixture.py --long-outline`. The ZIP stayed byte-identical. Windows Server 2025 ran build 26100 at 96 DPI, with a 902 × 572 composed ArcForge window in light appearance. Source commit `bd75ab45d570fcc9aea32fe7610b0bb29a82a03f` has the same tree `c6b2440ec0de206bd42c0305abbe0379bdb3f073` as [#339](https://github.com/stokaro/arcforge/pull/339) at `9137f55`.

| Input and state | Result |
| --- | --- |
| Press inside the populated first row and drag down | [8 selected](windows-x64/down-01-in-list.png). |
| Hold below the full Win32 window bounds | [At least 55 selected](windows-x64/down-02-outside-window.png), with 18 rows fitting the viewport. |
| Release below the window while additional rows are still available | [60 selected](windows-x64/down-03-released.png), with the first visible row and count stable for the following 800 ms. |
| Start near the bottom and drag up | [6 selected](windows-x64/up-01-in-list.png). |
| Hold above the full window bounds, then release | [At least 38 selected while held](windows-x64/up-02-outside-window.png) and [44 after release](windows-x64/up-03-released.png), with the earlier rows still available to scroll. |

The command strip and inspector remain legible at this width. With both panes open, the Name column clips the distinguishing digits from these short file names. The selected rows cannot be identified by name in these frames. Compact table sizing needs a separate correction.

The first hosted Windows ARM64 run could not foreground ArcForge. The isolated desktop replay below establishes the ARM64 result.

### Release while scrolling is still possible

The [Windows x64 replay](https://github.com/stokaro/arcforge/actions/runs/47144467005/attempts/2)
launched the clean release bundle at `e80b564f785adeda7e6120399c84976aa1360a75`
on Windows Server 2025, build 26100. The replay driver at
`e67e50b693437767a4d6dd7d14a3650917d91b3d` generated a 320-entry
fixture with `python scripts/generate_ui_fixture.py marquee-demo.zip --long-outline 320`.
The 902 × 572 window was active at 96 DPI in light appearance. Eighteen
rows fit in the viewport. The fixture remained byte-identical.

| Gesture | Selected inside | Selected while held outside | After release and settling |
| --- | ---: | ---: | --- |
| Down, below the window | 8 | 90 | [95 selected, first visible row 78](windows-x64-scroll-room/down-03-released.png) |
| Up, above the window | 6 | 41 | [47 selected, first visible row 45](windows-x64-scroll-room/up-03-released.png) |

Both counts and first visible row indices stayed stable for the following
800 ms, with additional rows available in each direction. The selected
numbered filenames remain legible. The trailing metadata still needs
horizontal scrolling at this width.

The same attempt passed all 12 pane transitions across the disabled,
enabled, and disabled-again system animation states, then restored the
original setting. Both marquee gestures also passed on the first attempt.
That attempt failed the separate motion check after a sample reported a
31-pixel Inspector width following a zero-width sample during collapse.
[Measurements](windows-x64-scroll-room/marquee.json) ·
[Bundle manifest](windows-x64-scroll-room/application-build-info.json) ·
[Full artifact](https://github.com/stokaro/arcforge/actions/runs/47144467005/artifacts/15745778489)

## Windows 11 ARM64

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47193558813)
ran the checksum-verified [Windows development bundle](https://github.com/stokaro/arcforge/actions/runs/47187818424/artifacts/15767856889)
from clean main `5a3b6b365af8184ee7182e9a671bf16663bcc7b6` (tree
`5d5971afb17c86c3b9f1786945fd79561e308e96`). The ZIP package SHA-256 is
`014956a4fe3234bd0ad0516797217ab864f42916778dafc2f118abd022a1f5c8`.
Windows 11 build 26200 used the light appearance, 96 DPI, and a 902 × 572
composed ArcForge window with native chrome. The Glow backend used the pinned
Mesa software driver for the runner.

The [probe source](https://github.com/stokaro/arcforge/tree/52df9720f320c758b172c41b2dec7aa82288e3f4)
ran the [existing Win32 input observer](../../scripts/check_windows_marquee.ps1)
on an isolated input desktop and restored the original desktop. The observer
generated `marquee-demo.zip` with
`python scripts/generate_ui_fixture.py marquee-demo.zip --long-outline 320`.
Eighteen Outline rows fit in the viewport. The fixture remained byte-identical.

| Drag direction | Selected in list | Selected while held outside | After release and settling |
| --- | ---: | ---: | --- |
| Down, below the window | 8 | 94 | [100 selected, first visible row 84](windows-11-arm64/down-03-released.png) |
| Up, above the window | 6 | 41 | [47 selected, first visible row 50](windows-11-arm64/up-03-released.png) |

Both counts and first visible row indices stayed stable for 800 ms with
additional rows available to scroll. The file names, menu labels, selection
counts, and inspector properties are readable. The right edge clips trailing
metadata when both panes are open at this width.

[Measurements](windows-11-arm64/marquee.json) ·
[Bundle manifest](windows-11-arm64/application-build-info.json) ·
[Pane motion](../desktop-pane-motion/README.md#windows-11-arm64) ·
[Full artifact](https://github.com/stokaro/arcforge/actions/runs/47193558813/artifacts/15769640366)

### Windows 11 ARM64 replay on `3798bda8`

The [main CI trace](https://github.com/stokaro/arcforge/actions/runs/47575587513)
recorded the ARM64 input observer as blocked because ArcForge could not get a
usable foreground frame. The [isolated replay](https://github.com/stokaro/arcforge/actions/runs/47581107901)
used the checksum-verified [bundle from that same run](https://github.com/stokaro/arcforge/actions/runs/47575587513/artifacts/15957532322),
clean source `3798bda8987aff1ca40306a8814a8b8462842e4d` and tree
`a6e97d8c351e39b98b40797b98c90297d8498647`. Windows 11 build 26200 used
light appearance, 96 DPI, pinned software OpenGL, and a 902 × 541 composed
window. The observer saw 16 rows at the start of the replay.

The [probe](https://github.com/stokaro/arcforge/tree/efb3208e3840d6d2867e59c54834c430cc291c31)
runs the existing Win32 observer in a temporary input desktop. The runner
reported CloudExperienceHost as its initial foreground window. The probe
restored that desktop afterward. It generated the same 320-entry
`marquee-demo.zip` and checked that both the source and its copied fixture
kept their bytes.

| Drag direction | Selected in list | Selected while held outside | After outside release and settling |
| --- | ---: | ---: | --- |
| Down, below the window | 7 | 82 | [88 selected, first visible row 74](windows-11-arm64-main/down-03-released.png) |
| Up, above the window | 5 | 33 | [40 selected, first visible row 46](windows-11-arm64-main/up-03-released.png) |

The observer required 800 ms of stable selection and first visible row
after each release, with more rows available to scroll. Both captures keep
the numbered file names, selection count, menu labels, and archive summary
readable. The Name, Modified, Size, and Kind columns remain visible, with
Ratio beyond the right edge at this width.

All twelve toolbar transitions passed with the archive still open. Each
pane closed and reopened with system animations disabled, enabled, and
disabled again. The system preference started enabled and was restored.
See the [Inspector during closing](windows-11-arm64-main/enabled-inspector-close-intermediate.png),
the [measurements](windows-11-arm64-main/marquee.json), and the
[original replay artifact](https://github.com/stokaro/arcforge/actions/runs/47581107901/artifacts/15957848897).
See [the empty workspace replay](../sidebar-resize/README.md#windows-11-arm64)
for held divider reversal and initial-width restoration.

### Windows 11 ARM64 at 125 percent

The clean main package `1e46f9365e5c6dc2dfc2ca9669affb5ee3812f13` passed
light and dark replays on Windows 11 ARM64 at a measured 120 DPI. Each native
1127 × 676 pixel frame includes the Windows caption. The runner verified the
bundle SHA-256, used a temporary input desktop, and restored the original
session. Windows Display Settings returned to 96 DPI, the framebuffer returned
to 1024 × 768, and both copies of the synthetic archive stayed byte-identical.
[Package](windows-11-arm64-125/package.json) · [Display](windows-11-arm64-125/display.json) ·
[Scale](windows-11-arm64-125/scale.json) · [Restored scale](windows-11-arm64-125/scale-restored.json)

| Pointer replay | Light | Dark |
| --- | --- | --- |
| Rows visible before dragging | 16 | 15 |
| Release below | 88 rows selected, first visible row 73 | 85 rows selected, first visible row 71 |
| Release above | 40 rows selected, first visible row 46 | 41 rows selected, first visible row 43 |

The first visible row and selection count were stable for 800 ms after each
release. Both toolbar buttons were then exercised with the Windows client-area
animation setting disabled, enabled, and disabled again. The 16 disabled
transitions sampled only the two endpoints. The eight enabled transitions
showed 4–7 intermediate widths. Both panes returned to their original widths
of 203 and 371 pixels, and the runner restored the original animation setting.

| Original frame | Light | Dark |
| --- | --- | --- |
| Held below the native window | [Light](windows-11-arm64-125/light/down-02-outside-window.png) | [Dark](windows-11-arm64-125/dark/down-02-outside-window.png) |
| Released below | [Light](windows-11-arm64-125/light/down-03-released.png) | [Dark](windows-11-arm64-125/dark/down-03-released.png) |
| Held above the native window | [Light](windows-11-arm64-125/light/up-02-outside-window.png) | [Dark](windows-11-arm64-125/dark/up-02-outside-window.png) |
| Released above | [Light](windows-11-arm64-125/light/up-03-released.png) | [Dark](windows-11-arm64-125/dark/up-03-released.png) |
| Inspector closing with animation | [Light](windows-11-arm64-125/light/enabled-inspector-close-intermediate.png) | [Dark](windows-11-arm64-125/dark/enabled-inspector-close-intermediate.png) |
| Files closed with animations disabled | [Light](windows-11-arm64-125/light/disabled-files-close-settled.png) | [Dark](windows-11-arm64-125/dark/disabled-files-close-settled.png) |

[Light measurements](windows-11-arm64-125/light/marquee.json) ·
[Dark measurements](windows-11-arm64-125/dark/marquee.json) ·
[Probe source](https://github.com/stokaro/arcforge/tree/3c1a1639b4e47e30f36572ed73d0db869ad86cd3) ·
[Original artifact](https://github.com/stokaro/arcforge/actions/runs/47622639496/artifacts/15976381843)

## macOS 26 ARM64

The [native run](https://github.com/stokaro/arcforge/actions/runs/46881715244) launched the shipping ARM64 development bundle with a fresh portable settings directory in light appearance. The AppKit window measures 944 × 628 points at 1× on macOS 26.7.2 (25G332). The bundle source `b81fa90bc651cede78e69fa760d271ec1bf52bfc` has the same tree as main `ebe4ae3106ba18976e2de0f4a99bc0b5cc1009c3`. The [Quartz harness](https://github.com/stokaro/arcforge/blob/866beb1e0dbc4248b19fc0405153f44fb807e075/scripts/check_macos_marquee.swift) ran from a separate revision. The run generated the 100-entry ZIP with `python3 scripts/generate_ui_fixture.py marquee-demo.zip --long-outline` and checked that its SHA-256 stayed `75e4b65a7d2c9844fc4df4702ce951a3b9731d57d2f2258881edccfb24331aaa`.

Start the downward drag in row whitespace, move below the window, hold, and release outside. Repeat upward, beginning above the horizontal scrollbar's hit area. The harness verifies the actual pointer is outside the foreground window before release. It reads row positions through Accessibility and selection from the blue bands in the WindowServer frames. The held captures use the row positions only; settled captures also record visible row IDs. The first visible row moves from 0 to 49 downward and from 49 to 15 upward. Both releases retain selection, with visible rows and selection stable in three later samples. [Full artifact](https://github.com/stokaro/arcforge/actions/runs/46881715244/artifacts/15602304305) · [Measurements](macos-26-arm64/marquee.json)

| Composed frame | Visible state | PNG SHA-256 |
| --- | --- | --- |
| [Down, held outside](macos-26-arm64/down-02-outside-window.png) | Selection is visible in the scrolled Outline while the pointer is below the window. | `40667b9a5e0d5d1e19db003184399ac9ab0e9de8795bbdea24d88694d9637a59` |
| [Down, released outside](macos-26-arm64/down-03-released.png) | The scroll and selection settle with space still available below. | `7456e335c926980b54817d229d3bb57e7bb3eea779af42a2da0a59bd5dee09fe` |
| [Up, held outside](macos-26-arm64/up-02-outside-window.png) | Earlier selected files reappear with the pointer held above the window. | `77ad17c07133b13bcfb36603f5da83b3f3dde2e3f0b2ed75b6c227e4f71a47cc` |
| [Up, released outside](macos-26-arm64/up-03-released.png) | Selection stays visible with earlier rows still available. | `776f1fa85258403c6d6409f4981d2bde3207f8be88030f569117ada2103da8f5` |
