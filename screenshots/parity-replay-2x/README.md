# Pane motion, held dividers and rectangle selection at 2×

These replays close the P1 parity checks for pane motion ([#478](https://github.com/stokaro/arcforge/issues/478)) and HiDPI pane interaction ([#474](https://github.com/stokaro/arcforge/issues/474)) under [#334](https://github.com/stokaro/arcforge/issues/334). On macOS, Windows, GNOME Wayland and Plasma Wayland the same three gestures ran with the desktop motion preference off and on:

- both pane toggles;
- a held divider that collapses, reopens and collapses again before release, then the pane restored to its width at drag start;
- rectangle selection dragged past the window edge, held there, and released outside the window.

All runs used GitHub-hosted runners. macOS ran on a virtual 2× display, because hosted macOS runners have no Retina panel. The virtual display shows the composed result and the measured widths. It does not show the frame cadence a person sees on a physical Retina or ProMotion panel. That check is the manual test [#693](https://github.com/stokaro/arcforge/issues/693), and it is not verified here.

## Sources

| Desktop | Run | Runner | ArcForge build |
| --- | --- | --- | --- |
| macOS | [48584491226](https://github.com/stokaro/arcforge/actions/runs/48584491226) | `macos-26-arm64` 20261130.0538.1, macOS 26.7.2 (25G332), Apple silicon | `a4d792c1161835e8601d97793add0ae52e8b960c`, packaged in the job with `cargo xtask package --target aarch64-apple-darwin` (Rust 1.100.1, Xcode 26.3, macOS SDK 26.2). The bundle's [build record](macos-26-2x/build-info.json) names that commit with no local changes. [Package digest](macos-26-2x/package.sha256) |
| Windows | [48578125104](https://github.com/stokaro/arcforge/actions/runs/48578125104) | See [Windows](#windows) | `c96f9977b60c516d0fbf1e3cfb1158409412e4ca`, debug build in the job |
| GNOME Shell | [48587572415](https://github.com/stokaro/arcforge/actions/runs/48587572415) | `ubuntu-24.04` 20261129.29.1 | The `x86_64-unknown-linux-gnu` package of pull request CI run [48578769945](https://github.com/stokaro/arcforge/actions/runs/48578769945). That run builds GitHub's merge `0dbfdd5790f3075d46f1e2edc8ad335266af3c83` of `a4d792c1` into `main`, whose tree `895c42c0` is the tree of `a4d792c1`. [Build record](gnome-wayland-2x/build-info.json) · [Merge parents](gnome-wayland-2x/package-source.json) · [Package digest](gnome-wayland-2x/package.sha256) |
| Plasma | [48587572415](https://github.com/stokaro/arcforge/actions/runs/48587572415) | `ubuntu-26.04` 20261129.15.1 | The same Linux package. [Build record](plasma-wayland-2x/build-info.json) |

`c96f9977` and `a4d792c1` differ in one unit test only (`crates/ui-egui/src/tests/help.rs`). The later commits on `feat/p1-closeout`, up to `5b16b5e0`, leave `side_pane.rs`, `marquee.rs` and the pane animation unchanged. One accessibility change (#688) moved archive rows on macOS and Windows to the interaction path and stable row ID that Linux already used. The Windows x64 CI selection and pane check passed with it on `8b1c658c` ([run 48584010420](https://github.com/stokaro/arcforge/actions/runs/48584010420)).

The replay scripts are the development-only copies under `scripts/` listed in [Reproduction](#reproduction). The workflow that ran them is [replay-workflow.yml](replay-workflow.yml). All frames use the light appearance.

## macOS 26 at virtual 2×

`scripts/probe_macos_retina_display.m` created a CGVirtualDisplay of 1480 × 960 points at 2960 × 1920 pixels ([display record](macos-26-2x/display.json)). `scripts/set_hosted_macos_reduce_motion.swift` set Reduce Motion through the accessibility preference and read it back. The [preference record](macos-26-2x/reduce-motion.txt) shows the initial value (on), each value used, and the restored value. Input used Quartz events, and Accessibility read the window, toolbar and rows. The frames are native window captures at backing scale 2, including the AppKit title bar and toolbar, without the desktop.

Fixtures: `python3 scripts/generate_pane_motion_fixture_648.py "Pane Motion.zip"` and `python3 scripts/generate_ui_fixture.py marquee-demo.zip --long-outline 200` ([digests](macos-26-2x/fixtures.sha256)).

### Pane toggles

A 1040 × 660 point window with both panes open. Files was toggled with its toolbar button and the Inspector with Command-I. Widths are in points, sampled from the ScreenCaptureKit stream of the composed window.

| Transition | Reduce Motion off | Reduce Motion on |
| --- | --- | --- |
| Close Files (220 pt) | Intermediate widths 191, 106, 71, 5. End at 451 ms | End width only, at 671 ms |
| Open Files | 10.5, 71, 107.5, 203.5. End at 354 ms | End width only, at 74 ms |
| Close Inspector (360 pt) | Seven intermediate widths from 358.5 to 36. End at 1062 ms, with one 447 ms interval between changed frames | End width only, at 488 ms |
| Open Inspector | Six intermediate widths from 23.5 to 321. End at 384 ms | End width only, at 143 ms |

Reports: [Reduce Motion off](macos-26-2x/reduce-motion-off/toggle.json) · [Reduce Motion on](macos-26-2x/reduce-motion-on/toggle.json). Frames: [before](macos-26-2x/reduce-motion-off/01-toggles-start.png) and [after](macos-26-2x/reduce-motion-off/02-toggles-end.png) with Reduce Motion off; [before](macos-26-2x/reduce-motion-on/01-toggles-start.png) and [after](macos-26-2x/reduce-motion-on/02-toggles-end.png) with it on.

The times run from the posted input to the first captured frame with the final width. On this virtual machine the capture stream lags the presented frame by up to several hundred milliseconds, as the [earlier hosted runs](../desktop-pane-motion/README.md) recorded. The 447 ms interval and the long end times with Reduce Motion on are therefore not frame cadence. #693 checks cadence on a physical display.

### Held dividers

A 1120 × 700 point window with 32 pinned "Saved folder" places, Files at 230 points and the Inspector at 300. Each divider was pressed and moved inward to its minimum, past it until the pane collapsed, back out until it reopened, and released. A second drag collapsed the pane again before release, and the View menu reopened it. The Inspector width is 1120 minus its leading edge.

| Stage | Files width | Inspector width |
| --- | --- | --- |
| Open | 230 | 299.5 |
| First move, held | 219 | 290.5 |
| Live resize, held | 195 | 284.5 |
| Minimum, held | 160 | 279.5 |
| Past the minimum, held | collapsed | collapsed |
| Moved back, held | 160 | 279.5 |
| Resized after reopening, held | 195 | 297.5 |
| Released | 195 | 297.5 |
| Second drag past the minimum, held | collapsed | collapsed |
| Reopened from the View menu | 195 | 297.5 |

Both Reduce Motion settings gave the same widths. The opposite pane kept its edge at every stage, and the Files title-bar section moved with the Files body. Reports: [off](macos-26-2x/reduce-motion-off/divider.json) · [on](macos-26-2x/reduce-motion-on/divider.json).

A second observer ([off](macos-26-2x/reduce-motion-off/drag.json) · [on](macos-26-2x/reduce-motion-on/drag.json)) recorded a continuous drag of each divider in a 994 × 676 point window: 124 pointer events per divider, inward, outward, back and inward again. In every captured frame the Files header edge kept its offset from the Files body edge before the drag, and the Inspector tab strip stayed within 0.5 points of its offset from the Inspector body. The observer dropped no samples. The divider-motion regression recorded in [#474](https://github.com/stokaro/arcforge/issues/474), at 1× with the Glow renderer, had measured 9 to 20 points at the 95th percentile and up to 24 points between the Inspector tab strip and the archive body.

| Frame | Reduce Motion off | Reduce Motion on |
| --- | --- | --- |
| Files open | [03](macos-26-2x/reduce-motion-off/03-files-open.png) | |
| Files at its minimum, held | [04](macos-26-2x/reduce-motion-off/04-files-minimum-while-held.png) | |
| Files collapsed, held | [05](macos-26-2x/reduce-motion-off/05-files-collapsed-while-held.png) | [03](macos-26-2x/reduce-motion-on/03-files-collapsed-while-held.png) |
| Files reopened, held | [06](macos-26-2x/reduce-motion-off/06-files-reopened-while-held.png) | [04](macos-26-2x/reduce-motion-on/04-files-reopened-while-held.png) |
| Files released open | [07](macos-26-2x/reduce-motion-off/07-files-released-open.png) | |
| Files collapsed again, held | [08](macos-26-2x/reduce-motion-off/08-files-collapsed-again-while-held.png) | |
| Files reopened from the View menu | [09](macos-26-2x/reduce-motion-off/09-files-reopened-from-menu.png) | [05](macos-26-2x/reduce-motion-on/05-files-reopened-from-menu.png) |
| Inspector open | [10](macos-26-2x/reduce-motion-off/10-inspector-open.png) | |
| Inspector at its minimum, held | [11](macos-26-2x/reduce-motion-off/11-inspector-minimum-while-held.png) | |
| Inspector collapsed, held | [12](macos-26-2x/reduce-motion-off/12-inspector-collapsed-while-held.png) | [06](macos-26-2x/reduce-motion-on/06-inspector-collapsed-while-held.png) |
| Inspector reopened, held | [13](macos-26-2x/reduce-motion-off/13-inspector-reopened-while-held.png) | [07](macos-26-2x/reduce-motion-on/07-inspector-reopened-while-held.png) |
| Inspector released open | [14](macos-26-2x/reduce-motion-off/14-inspector-released-open.png) | |
| Inspector collapsed again, held | [15](macos-26-2x/reduce-motion-off/15-inspector-collapsed-again-while-held.png) | |
| Inspector reopened from the View menu | [16](macos-26-2x/reduce-motion-off/16-inspector-reopened-from-menu.png) | [08](macos-26-2x/reduce-motion-on/08-inspector-reopened-from-menu.png) |

### Rectangle selection released outside the window

`marquee-demo.zip` with 200 entries in Outline, in a 1120 × 700 point window. The drag starts in the empty part of a Name cell, crosses rows inside the list, then holds the button outside the window before release. The counts are rendered selected rows among the visible rows. After release, the harness checked three times at 220 ms intervals that neither the visible rows nor the selection changed, and that the fixture file was unchanged.

| Direction | Reduce Motion off | Reduce Motion on | Frames (off) |
| --- | --- | --- | --- |
| Down, held 2.5 s below the window | 14 rows selected inside the list. After release rows 56 to 84 are visible, 28 of them drawn selected | Rows 57 to 85 visible after release, 28 drawn selected | [In list](macos-26-2x/reduce-motion-off/17-marquee-down-in-list.png) · [Held below](macos-26-2x/reduce-motion-off/18-marquee-held-below-window.png) · [Released](macos-26-2x/reduce-motion-off/19-marquee-down-released.png) |
| Up, held 2 s above the window | 12 rows selected inside the list. After release rows 10 to 39 are visible, 27 of them drawn selected | Rows 12 to 40 visible after release, 27 drawn selected | [In list](macos-26-2x/reduce-motion-off/20-marquee-up-in-list.png) · [Held above](macos-26-2x/reduce-motion-off/21-marquee-held-above-window.png) · [Released](macos-26-2x/reduce-motion-off/22-marquee-up-released.png) |

Reports: [off](macos-26-2x/reduce-motion-off/marquee.json) · [on](macos-26-2x/reduce-motion-on/marquee.json). Frames with Reduce Motion on: [held below](macos-26-2x/reduce-motion-on/09-marquee-held-below-window.png) · [held above](macos-26-2x/reduce-motion-on/10-marquee-held-above-window.png).

## Windows

[Run 48578125104](https://github.com/stokaro/arcforge/actions/runs/48578125104) replayed Windows on an isolated interactive desktop in light appearance. Input used Win32 `SetCursorPos` and `SendInput`. UI Automation read the row names and the selected count, and the frames are composed window captures including the native caption. The pull request CI run for `c96f9977` stopped before its Windows packages because of an unrelated unit test. Each job therefore checked out `c96f9977`, built it with the pinned toolchain in the debug profile that the CI desktop checks use, and recorded the binary digest. The window was 902 × 541 DIPs, so the ARM64 frames are 1354 × 812 pixels. In `marquee.json`, `source_commit` names the probe commit that held the scripts. The build records name the ArcForge source.

| Runner | Display | Build |
| --- | --- | --- |
| Windows 11 ARM64, build 26200 (`win11-vs2026-arm64` 20261127.230.1) | 1920 × 1080 at 150% (144 DPI), set through Display Settings for the replay and restored to 1024 × 768 at 100% afterwards | [Build record](windows-11-arm64-150/build-info.json) · [Display mode](windows-11-arm64-150/display.json) · [Scale](windows-11-arm64-150/scale.json) · [Restored scale](windows-11-arm64-150/scale-restored.json) |
| Windows Server 2025 x64, build 26100 (`win25-vs2026` 20261129.326.1) | 1024 × 768 at 100% (96 DPI) | [Build record](windows-server-x64-96/build-info.json) |

At 1920 × 1080 the ARM64 Display Settings page offered 100%, 125%, 150% and 175%, so 200% is not available on this runner. 150% was used because the 1100-point window fits there with the taskbar.

### Pane toggles with client-area animation off and on

The replay clicks the Files and Inspector toolbar buttons with the system client-area animation setting off, on, and off again, then restores the original setting. Each transition is sampled from the composed window.

| Runner | Animation off (8 transitions) | Animation on (4 transitions) | Frames and report |
| --- | --- | --- | --- |
| Windows 11 ARM64, 150% | Endpoint only, no intermediate width | Four intermediate widths each, settled in 350 to 459 ms | [Files closed, off](windows-11-arm64-150/01-files-closed-motion-off.png) · [Inspector closing, on](windows-11-arm64-150/02-inspector-closing-motion-on.png) · [Files closed, off again](windows-11-arm64-150/03-files-closed-motion-off-again.png) · [Report](windows-11-arm64-150/marquee.json) |
| Windows Server 2025 x64, 96 DPI | Endpoint only, no intermediate width | Four or five intermediate widths each, settled in 298 to 397 ms | [Files closed, off](windows-server-x64-96/01-files-closed-motion-off.png) · [Inspector closing, on](windows-server-x64-96/02-inspector-closing-motion-on.png) · [Files closed, off again](windows-server-x64-96/03-files-closed-motion-off-again.png) · [Report](windows-server-x64-96/marquee.json) |

The capture loop samples the window every 30 to 95 ms on a software OpenGL renderer. The samples show that intermediate widths exist; they do not measure the frame rate a user sees.

### Held divider

Each divider is pressed once, moved inward, past the collapse threshold, back out, and past the threshold again before release. The toolbar button then reopens the pane. Widths are in physical pixels.

| Runner | Files: start, narrowed, collapsed, reversed, collapsed, released, reopened | Inspector: same stages | Frames and report |
| --- | --- | --- | --- |
| Windows 11 ARM64, 150% | 331, 284, 0, 291, 0, 0, 331 | 496, 457, 0, 477, 0, 0, 496 | [Open](windows-11-arm64-150/04-dividers-open.png) · [Files collapsed](windows-11-arm64-150/05-files-collapsed-while-held.png) · [Files reopened](windows-11-arm64-150/06-files-reopened-while-held.png) · [Inspector collapsed](windows-11-arm64-150/07-inspector-collapsed-while-held.png) · [Inspector reopened](windows-11-arm64-150/08-inspector-reopened-while-held.png) · [Restored](windows-11-arm64-150/09-dividers-restored.png) · [Report](windows-11-arm64-150/divider.json) |
| Windows Server 2025 x64, 96 DPI | 220, 189, 0, 194, 0, 0, 220 | 330, 304, 0, 318, 0, 0, 330 | [Open](windows-server-x64-96/04-dividers-open.png) · [Files collapsed](windows-server-x64-96/05-files-collapsed-while-held.png) · [Files reopened](windows-server-x64-96/06-files-reopened-while-held.png) · [Inspector collapsed](windows-server-x64-96/07-inspector-collapsed-while-held.png) · [Inspector reopened](windows-server-x64-96/08-inspector-reopened-while-held.png) · [Restored](windows-server-x64-96/09-dividers-restored.png) · [Report](windows-server-x64-96/divider.json) |

The other pane kept its width at every stage. Each collapsed pane stayed closed after release and reopened at the width it had when the drag started.

### Rectangle selection released outside the window

The fixture is `scripts/generate_ui_fixture.py marquee-demo.zip --long-outline 320` (SHA-256 `f6d8e71bb80e1c07737acd799aa394b8f1125268e6fcdbdb9c93cba893c49f21`). The drag starts in the empty part of a Name cell, crosses the list, and holds beyond the window edge before release. The counts are the selected rows inside the list, while held outside, and after release. The report then checks for 800 ms that neither the count nor the first visible row changes, and that the fixture is unchanged.

| Runner | Down: selected rows, first visible row | Up: selected rows, first visible row | Frames |
| --- | --- | --- | --- |
| Windows 11 ARM64, 150% | 7, 83, 91. Row 0, 69, 77 | 5, 32, 41. Row 77, 59, 48 | [In list](windows-11-arm64-150/10-marquee-down-in-list.png) · [Held below](windows-11-arm64-150/11-marquee-held-below-window.png) · [Released](windows-11-arm64-150/12-marquee-down-released.png) · [In list](windows-11-arm64-150/13-marquee-up-in-list.png) · [Held above](windows-11-arm64-150/14-marquee-held-above-window.png) · [Released](windows-11-arm64-150/15-marquee-up-released.png) |
| Windows Server 2025 x64, 96 DPI | 7, 84, 91. Row 0, 70, 77 | 6, 36, 43. Row 77, 55, 46 | [In list](windows-server-x64-96/10-marquee-down-in-list.png) · [Held below](windows-server-x64-96/11-marquee-held-below-window.png) · [Released](windows-server-x64-96/12-marquee-down-released.png) · [In list](windows-server-x64-96/13-marquee-up-in-list.png) · [Held above](windows-server-x64-96/14-marquee-held-above-window.png) · [Released](windows-server-x64-96/15-marquee-up-released.png) |

## GNOME Shell Wayland at 2×

GNOME Shell 46.0 (mutter 46.2, `libmutter-14-0` 46.2-1ubuntu0.24.04.18) ran nested on Xvfb as a gnome-session component, with `--force-animations` so that software rendering does not turn animations off. The dummy monitor was 2880 × 1800 at integer scale 2 ([display configuration](gnome-wayland-2x/display-config.txt) · [Wayland globals](gnome-wayland-2x/wayland-info.txt)). The Settings portal used xdg-desktop-portal 1.18.4 with the GNOME 46.2 and GTK 1.15.1 backends ([versions](gnome-wayland-2x/versions.txt)). Mesa 25.2.8 rendered in software.

The motion preference is `org.gnome.desktop.interface enable-animations`, set with `gsettings`. Before each replay the harness waited until the Settings portal reported the new value, as ArcForge reads it. ArcForge ran as a native Wayland client. Its surface was 1100 × 675 points and used buffer scale 2. The compositor also offered a preferred fractional scale of 240 (2×).

The frames are the whole Xvfb screen of 3000 × 1940 pixels. They contain the nested compositor's 2880 × 1800 output with the GNOME top bar, which shows only the time, the window's client-side title bar, and the compositor's cursor. Input used XTEST on the outer X server. The compositor draws the resize cursor into the frame, so the divider was held 60 points below the measured row.

## Plasma Wayland at 2×

KWin 6.6.7 (`kwin-wayland` 4:6.6.7-0ubuntu0.1, plasma-workspace 6.6.7) ran nested on Xvfb with the offscreen platform. KWin's output store kept the output at 1× despite `--scale 2`, so `kscreen-doctor output.1.scale.2` set 2× through output management: output X11-0, mode 2880 × 1800, logical geometry 1440 × 900, scale 2 ([outputs](plasma-wayland-2x/outputs.txt) · [before the change](plasma-wayland-2x/outputs-before.txt) · [Wayland globals](plasma-wayland-2x/wayland-info.txt)). The portal was xdg-desktop-portal 1.21.1 with the KDE backend 6.6.7. Mesa 26.2.4 rendered in software ([versions](plasma-wayland-2x/versions.txt)).

The motion preference is `AnimationDurationFactor` in the `KDE` group of `kdeglobals`, written with `kwriteconfig6 --notify` (0 for off, 1 for on). ArcForge reads it together with the portal's `org.freedesktop.appearance reduced-motion` key. Before each replay the harness waited until both reported the new value. The portal's own `org.kde.kdeglobals.KDE` copy of the factor stayed at `0` throughout and is recorded for reference. ArcForge's surface was 1100 × 640 points and used the preferred fractional scale of 240 (2×).

The frames are the whole Xvfb screen, as on GNOME, with the Breeze server-side title bar and no panel. The title bar shows the generic Wayland icon, because the nested session has no desktop entry for ArcForge. Files lists Home and its folders, from the Plasma places. Both are properties of the test session.

## Wayland results

Fixture: `python3 scripts/generate_ui_fixture.py marquee-demo.zip --long-outline 320`, SHA-256 `f6d8e71bb80e1c07737acd799aa394b8f1125268e6fcdbdb9c93cba893c49f21`, the same as on Windows. The binary digest in each report is `c8f741c8d5cc…`, identical on both desktops. Widths are in points, Files at 220 and the Inspector at 330 at the start.

### Pane toggles

Toolbar clicks closed and reopened Files, then the Inspector. The harness sampled the composed frame.

| Desktop | Motion off (4 transitions) | Motion on (4 transitions) |
| --- | --- | --- |
| GNOME Shell | End width only, first changed sample at 94 to 146 ms | Two or three intermediate widths, end at 343 to 391 ms |
| Plasma | End width only, first changed sample at 30 to 62 ms | Seven to eleven intermediate widths, end at 292 to 314 ms |

The other pane kept its width in every sample. The sample interval reflects software rendering and screen capture, not the frame rate a user sees.

### Held dividers

| Stage | Files width | Inspector width |
| --- | --- | --- |
| Start | 220 | 330 |
| Moved inward, held | 189.5 | 300 |
| Past the minimum, held | 0 | 0 |
| Moved back, held | 199.5 | 320 |
| Past the minimum again, held | 0 | 0 |
| Released | 0 | 0 |
| Restored from the toolbar | 220 | 330 |

GNOME and Plasma gave the same widths with motion off and on, and the other pane kept its width at every stage.

### Rectangle selection released outside the window

The drag starts in the empty part of a Name cell, selects rows inside the list, and holds below or above the window before release. The harness read the selection count from the status bar and the first visible row from the Name column. It confirmed from the Wayland client trace that the release arrived with the pointer outside the surface (y 726.5 or −53.5 on GNOME, 746 or −53.5 on Plasma), and that 800 ms after release the frame had not changed. The fixture was unchanged after each replay.

| Desktop and motion | Down: selected inside, held, after release. First visible row | Up: same counts. First visible row |
| --- | --- | --- |
| GNOME, off | 7, 50, 147. Row 0, then 133 | 7, 50, 147. Row 133, then 0 |
| GNOME, on | 7, 51, 134. Row 0, then 120 | 7, 50, 134. Row 120, then 0 |
| Plasma, off | 7, 55, 113. Row 0, then 99 | 7, 54, 111. Row 99, then 2 |
| Plasma, on | 7, 54, 100. Row 0, then 86 | 7, 54, 98. Row 86, then 2 |

Reports: GNOME [off](gnome-wayland-2x/motion-disabled.json) · [on](gnome-wayland-2x/motion-enabled.json); Plasma [off](plasma-wayland-2x/motion-disabled.json) · [on](plasma-wayland-2x/motion-enabled.json).

### Frames

Frame 01 is from the motion-off replay. The others are from the motion-on replay.

| Scene | GNOME Shell | Plasma |
| --- | --- | --- |
| Files closed, motion off | [01](gnome-wayland-2x/01-files-closed-motion-off.png) | [01](plasma-wayland-2x/01-files-closed-motion-off.png) |
| Inspector closing, motion on | [02](gnome-wayland-2x/02-inspector-closing-motion-on.png) | [02](plasma-wayland-2x/02-inspector-closing-motion-on.png) |
| Both panes open | [03](gnome-wayland-2x/03-panes-open.png) | [03](plasma-wayland-2x/03-panes-open.png) |
| Files collapsed, held | [04](gnome-wayland-2x/04-files-collapsed-while-held.png) | [04](plasma-wayland-2x/04-files-collapsed-while-held.png) |
| Files reopened, held | [05](gnome-wayland-2x/05-files-reopened-while-held.png) | [05](plasma-wayland-2x/05-files-reopened-while-held.png) |
| Files restored | [06](gnome-wayland-2x/06-files-restored.png) | [06](plasma-wayland-2x/06-files-restored.png) |
| Inspector collapsed, held | [07](gnome-wayland-2x/07-inspector-collapsed-while-held.png) | [07](plasma-wayland-2x/07-inspector-collapsed-while-held.png) |
| Inspector reopened, held | [08](gnome-wayland-2x/08-inspector-reopened-while-held.png) | [08](plasma-wayland-2x/08-inspector-reopened-while-held.png) |
| Inspector restored | [09](gnome-wayland-2x/09-inspector-restored.png) | [09](plasma-wayland-2x/09-inspector-restored.png) |
| Outline open | [10](gnome-wayland-2x/10-marquee-outline-open.png) | [10](plasma-wayland-2x/10-marquee-outline-open.png) |
| Held below the window | [11](gnome-wayland-2x/11-marquee-held-below-window.png) | [11](plasma-wayland-2x/11-marquee-held-below-window.png) |
| Released below | [12](gnome-wayland-2x/12-marquee-down-released.png) | [12](plasma-wayland-2x/12-marquee-down-released.png) |
| Held above the window | [13](gnome-wayland-2x/13-marquee-held-above-window.png) | [13](plasma-wayland-2x/13-marquee-held-above-window.png) |
| Released above | [14](gnome-wayland-2x/14-marquee-up-released.png) | [14](plasma-wayland-2x/14-marquee-up-released.png) |

## Visual review

Text, icons and row separators are sharp in every frame at 2× and at 150%, with no scaled bitmaps.

- macOS: the AppKit title bar and toolbar stay in place while the panes move, and the toolbar's sidebar section follows the Files width. At the 160 point minimum, the Files labels and the Search Files field truncate as intended.
- Windows: the caption and toolbar stay in place while the panes move.
- GNOME and Plasma: GNOME has no server-side decorations, so the title bar there is client-side. Plasma draws its Breeze title bar. In GNOME frame 02 the Inspector's empty-state line is cut at the moving pane edge. It is a transient frame, and the line is whole when the pane is open.
- All four: in the held-outside frames the list fades the selected rows under its top and bottom edges. The narrow rectangle outline in the Modified column is visible only there, because elsewhere it lies on the selection fill.

The windows are smaller than a typical desktop window so that the outside-window gestures have room. Column widths in these frames are not a layout reference.

## Reproduction

The workflow [replay-workflow.yml](replay-workflow.yml) runs on GitHub-hosted runners only. The scripts that change display or motion settings or send input refuse to run anywhere else. The workflow's header explains how to rerun it. It uses these development-only scripts:

| Script | Use |
| --- | --- |
| `scripts/probe_macos_retina_display.m` | Virtual 2× display on hosted macOS |
| `scripts/set_hosted_macos_reduce_motion.swift` | Set and read Reduce Motion |
| `scripts/probe_macos_retina_toggle_648.swift` | macOS pane toggle observer |
| `scripts/check_macos_pane_width_restoration.swift` | macOS held divider stages |
| `scripts/probe_macos_retina_drag_648.swift` | macOS continuous divider drag observer |
| `scripts/check_macos_marquee.swift` | macOS rectangle selection outside the window |
| `scripts/generate_pane_motion_fixture_648.py` | `Pane Motion.zip` for the drag observer |
| `scripts/probe_p1_parity_display.ps1`, `scripts/probe_windows_motion_scale.ps1` | Windows display mode and scale, restored afterwards |
| `scripts/check_windows_divider_reversal.ps1` | Windows held divider, through `scripts/run_windows_native_desktop.ps1 -Check HeldDivider` |
| `scripts/probe_p1_parity_wayland.sh` | Nested GNOME Shell or KWin session at 2×, portal setup |
| `scripts/check_wayland_pane_replay.py` | Wayland toggles, dividers and rectangle selection |

The Windows toggles and rectangle selection use the existing `scripts/check_windows_marquee.ps1`.
