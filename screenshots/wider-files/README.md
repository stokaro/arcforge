# More room for long names in Files

Files can grow to half the window if the archive and inspector have room.
In the Mac window below the old limit was about 335 points. After reopening
Files at 480 points, long folder names fit on a single line and the inspector
stays at 300 points. The title bar and list meet at the same divider.

![Reopened Files pane with long folder names, an open ZIP and its inspector](macos/01-restored.png)

| Light desktop | Original capture | What the replay measured |
| --- | --- | --- |
| macOS 26.7.3 (25G342), Apple silicon, AppKit, 2× | [Whole window, 1,174 × 700 points](macos/01-restored.png) | Both edges at 480 points on release and after the View shortcut, with Reduce Motion on and off |
| Windows Server 2025 x64, build 26100, 96 dpi | [Whole window, 946 × 591 pixels](windows/01-reversed.png) | At the 320-point pointer position the Files edge is at 319 and the inspector remains 330 points wide |
| Plasma Wayland, Ubuntu 26.04 x64, 2× | [Nested desktop with KWin title bar](plasma/01-reversed.png) | 439.5 points at the 440-point pointer position, inspector 330 |
| GNOME Wayland, Ubuntu 24.04 x64, 2× | [Nested desktop with GNOME title bar](gnome/01-reversed.png) | 439.5 points at the 440-point pointer position, inspector 330 |

Windows and Linux show the empty workspace during a reversal without
releasing the button. The central open and create actions remain distinct
and the right pane keeps its empty-state text. The Linux client is
1,100 × 640 logical points on a 3,000 × 1,940 pixel outer display. Both
motion settings gave the same divider positions. The PNGs include the
desktop outside each nested compositor. The macOS display was a hosted
virtual Retina display. These measurements cover positions, not frame pacing
on a physical display.

## Reproduce

1. On a disposable Mac use `cargo xtask package --target aarch64-apple-darwin`.
   Generate `Field Notes.zip` with `python3 scripts/generate_ui_fixture.py
   "Field Notes.zip" --images`. The [Mac and Windows workflow](https://github.com/stokaro/arcforge/blob/5c6daea7f14fdd65c8c677ff5982b0804ddb9dfc/.github/workflows/probe-wider-files.yml)
   creates 32 empty folders with long names, pins them in isolated settings,
   and starts at Files 230 and Inspector 300. Run
   [the AppKit observer](../../scripts/check_macos_pane_width_restoration.swift)
   with the app, report folder and ZIP. Collapse Files, reverse without
   releasing, drag to 480, and release. Collapse again and use the View
   shortcut. Inspect `sidebar.json` and the tenth Files frame after reopening.
2. On Windows and Linux build `cargo build --locked --target "$TARGET" -p arcforge`
   for `x86_64-pc-windows-msvc` and `x86_64-unknown-linux-gnu` respectively.
   On Windows run [the divider replay](../../scripts/check_windows_divider_reversal.ps1)
   with `-Application` and `-Output`. Check the fourth frame while the button
   is held, then verify both panes restore their starting widths after release
   in the collapsed state.
3. On Linux use [the Wayland replay](../../scripts/probe_p1_parity_wayland.sh)
   with `plasma` or `gnome`, the executable, a generated
   `--long-outline 320` ZIP, an empty output folder and the source commit.
   The divider gesture precedes opening that ZIP for rectangle selection.
   Inspect `divider-files-reopened-while-held.png` against `replay.json`.

[macOS and Windows jobs](https://github.com/stokaro/arcforge/actions/runs/49936570362)
built `f247ac5aab7f142d0e8fd3d67f5577ba549ab935`. The GNOME
selection observer later timed out in OCR in that run. The
[final Wayland jobs](https://github.com/stokaro/arcforge/actions/runs/49938123242)
built `8262e284af67b9c59370f62d738ecb489a5d1752`. They measured
selection after release, so recognition time could no longer extend a drag.
The desktop pane code is identical in both snapshots. The [Linux workflow](https://github.com/stokaro/arcforge/blob/721c315cbbdef108206f0fab13e7e20a7b17aa48/.github/workflows/probe-wider-files.yml)
checks out the recorded source explicitly.
