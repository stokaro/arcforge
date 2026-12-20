# Window moves between displays with different scales

These are the replays of the manual checks
[#682](https://github.com/stokaro/arcforge/issues/682) (macOS, a 2× display
and a 1× display) and [#683](https://github.com/stokaro/arcforge/issues/683)
(Windows, a 100% monitor and a 150% monitor), part of
[#41](https://github.com/stokaro/arcforge/issues/41). Both run in disposable
machines with two displays, one of them virtual. Every step of each issue is
replayed with synthetic pointer and keyboard input, and the window is
measured through the platform's accessibility interface and captured after
each step.

The displays are virtual. These replays do not show how text looks on a real
Retina panel or a real 150% monitor, over real cables, or when a display is
plugged in or removed while ArcForge runs.

## Build

The replays started with the packages of CI run
[50488198367](https://github.com/stokaro/arcforge/actions/runs/50488198367)
on `main`, commit `6f9b7e79428c75e25935ce598db228c7d5858489`, the latest
successful CI run of `main` when the replays ran (a later run of `main`,
50558204275, had a failing native job).

| Platform | Artifact | Package | SHA-256 |
| --- | --- | --- | --- |
| macOS ARM64 | `arcforge-aarch64-apple-darwin` | `arcforge-0.1.0-dev-aarch64-apple-darwin-free.zip` | `7a50b21f25e75c03cbd2239bf050bdf9c4144bbc92fd190d1d417e7657d58d58` |
| Windows x64 | `arcforge-x86_64-pc-windows-msvc` | `arcforge-0.1.0-dev-x86_64-pc-windows-msvc.zip` | `15da2c2abad766cd392f6c25fd5fbf94100f2625cd6ce2bd879888a4736a6037` |
| Windows ARM64 | `arcforge-aarch64-pc-windows-msvc` | `arcforge-0.1.0-dev-aarch64-pc-windows-msvc.zip` | `c9476bdbbaa1ef792e72b42bdbdd6d3f6aecacf6ce787ac952068765f9f59b78` |

The macOS package passed. The original Windows packages failed steps 4, 5, 7 and 10.
Both the debug build and the [updated Windows packages](#release-replay) passed.

## macOS: a 2× display and a 1× display (#682)

| Item | macOS 26 | macOS 15 |
| --- | --- | --- |
| System | macOS 26.6.2 (25G83), arm64 | macOS 15.7.7 (24G720), arm64 |
| Machine | Tart 2.42.0 clone of the macOS 26 test image, `VirtualMac2,1`, on an Apple silicon host | Tart 2.42.0 clone of the macOS 15 test image, `VirtualMac2,1`, on the same host |
| Captures | [macos-26-arm64](macos-26-arm64/) | [macos-15-arm64](macos-15-arm64/) |
| Report | [replay.json](macos-26-arm64/replay.json), [display-pair.json](macos-26-arm64/display-pair.json) | [replay.json](macos-15-arm64/replay.json), [display-pair.json](macos-15-arm64/display-pair.json) |
| Fixture | 22 entries: the issue's 8 reports and 13 desktop pictures | 18 entries: the 8 reports and 9 desktop pictures |

The main display, "Virtual Retina", stands in for the built-in Retina
panel: 1512 × 982 points at 2× (3024 × 1964 pixels). The VM's own display,
"Apple Virtual", is the standard monitor: 1920 × 1080 at 1×, to the right of
the main display (its origin at x = 1512 points). "Displays have separate
Spaces" stays at its default, on. The appearance is Light.

[`probe_macos_display_pair.m`](../../scripts/probe_macos_display_pair.m)
makes the 2× display with `CGVirtualDisplay`, a private CoreGraphics class.
It is a test helper only: it is not part of ArcForge, and it refuses to run
unless the machine reports a `VirtualMac` model and a hypervisor.
[`check_macos_display_moves.swift`](../../scripts/check_macos_display_moves.swift)
then makes the fixture with the issue's commands, starts the packaged
`ArcForge.app` and replays the steps with Quartz pointer drags on the title
bar and window edge and Quartz key events. It reads the window frame, rows,
toolbar and Inspector through the Accessibility API.

The window images are `screencapture -l` captures of one window with its
title bar and toolbar and without its shadow, at the backing scale of the
display that renders the window. The images named `*-displays-*.jpg` are
captures of each whole display, with the menu bar, Dock and desktop; they
show which display shows the window. To keep the repository small they are
re-encoded as JPEG at quality 60, and the 2× display images are reduced to
1512 pixels wide. The window PNGs are unaltered.

Sharpness is measured, not only looked at. For a 2× capture, "pair detail"
compares the change of brightness inside each pair of device pixels with the
change across pairs. A window drawn at 2× gives about 1; a 1× frame enlarged
to 2× gives about 0.23 (step 5 measures this on its own 1× capture).

### Results

Both systems passed every step with no problem recorded.

| Step | What the replay did | macOS 26 | macOS 15 |
| --- | --- | --- | --- |
| 1 | Start on the 2× display, open the fixture with Command-O through the Open panel | Started on the 2× display, 1280 × 800 points | Same |
| 2 | Expand `Documents`, select `Report number 1…`, Inspector on | Preview shows "Entry 1" | Same |
| 3 | Capture on the 2× display | [03](macos-26-arm64/03-main-on-retina.png): 2560 × 1600 pixels, pair detail 1.018 | [03](macos-15-arm64/03-main-on-retina.png): pair detail 1.021 |
| 4 | Drag by the title bar onto the 1× display and release | Arrived at 1280 × 800 points; three captures 0, 0.5 and 1.5 s after the release are identical | Same |
| 5 | Capture on the 1× display | [05](macos-26-arm64/05-main-on-standard.png): 1280 × 800 pixels | [05](macos-15-arm64/05-main-on-standard.png) |
| 6 | Drag the corner to 980 × 440 points and back to 1280 × 440, select `Report number 2…`, scroll the list with the wheel | [06a](macos-26-arm64/06a-main-narrower-on-standard.png), [06b](macos-26-arm64/06b-main-scrolled-on-standard.png): the list scrolled, the selection and its preview kept | [06a](macos-15-arm64/06a-main-narrower-on-standard.png), [06b](macos-15-arm64/06b-main-scrolled-on-standard.png): same |
| 7 | Drag to straddle both displays, 640 points on each | [07](macos-26-arm64/07-main-straddling.png): drawn at 2×, pair detail 1.001; shown on the 2× display only ([2×](macos-26-arm64/07-displays-retina.jpg), [1×](macos-26-arm64/07-displays-standard.jpg)) | [07](macos-15-arm64/07-main-straddling.png): pair detail 1.006; same ([2×](macos-15-arm64/07-displays-retina.jpg), [1×](macos-15-arm64/07-displays-standard.jpg)) |
| 8 | Drag completely back to the 2× display | [08](macos-26-arm64/08-main-back-on-retina.png): pair detail 1.001, scroll position and selection kept | [08](macos-15-arm64/08-main-back-on-retina.png): pair detail 1.006 |
| 9 | Move to the 1× display, Command-Q, start again | [09](macos-26-arm64/09-main-after-restart.png): opened on the 1× display at the frame it was closed with, 1280 × 440 points, as an empty window ([2×](macos-26-arm64/09-displays-retina.jpg), [1×](macos-26-arm64/09-displays-standard.jpg)) | [09](macos-15-arm64/09-main-after-restart.png): same |
| 10 | Settings (Command-Comma) and the detached Preview (Space on a row) to the 1× display and back | Settings 800 × 540 and Preview 780 × 572 points on both displays; 2× pair detail 0.97 and 1.0 | Settings 800 × 540 and Preview 780 × 568 points; pair detail 0.97 and 0.99 |

On both displays and on both systems the window kept its size in points.
The toolbar stayed 52 points high, rows 20 points apart, the Files pane
227.4 points wide. The Inspector stayed 425.4 points wide on macOS 26; on
macOS 15 it was 423.5 points on the 2× display and 424 on the 1× display,
half a point of rounding to whole device pixels.
No text that was visible on one display was cut off on the other; the
narrower window truncates long names in the middle, as it does on one
display. ArcForge used no measurable CPU while idle after each move (at most
0.3% of one core over 3 seconds).

Step 4 asks for a short recording only when something looks wrong. Nothing
did, so there is none; the three identical captures after the release show
that no frame of the wrong size stayed. In step 7 macOS shows a straddling
window on one display only, because each display has its own Spaces; it was
the 2× display in both runs, and the window was drawn for it. In step 9 the
archive is not reopened, as ArcForge does not reopen archives at launch.
The display captures show a "Quick Look Previewer Extension Added"
notification, because the package was registered on these fresh systems.

Run each replay in a clone of the test images with
[`macos_test_vm.py`](../../scripts/macos_test_vm.py): copy the package and
the two scripts into the VM, then in the VM

```sh
mkdir -p out bundle && ditto -x -k arcforge-*.zip bundle
xcrun clang -fobjc-arc -framework AppKit -framework CoreGraphics probe_macos_display_pair.m -o pair
./pair out/display-pair.json &
xcrun swiftc -O check_macos_display_moves.swift -o moves && ./moves bundle/arcforge-*/ArcForge.app out
kill %1
```

## Windows: a 100% monitor and a 150% monitor (#683)

The original packages exposed a scaling defect. Both fixed builds pass
all ten steps on both architectures.

| Item | x64 | ARM64 |
| --- | --- | --- |
| System | Windows Server 2025 Datacenter 24H2, build 26100.34034 | Windows 11 Enterprise 25H2, build 26200.10251 (the registry's product name says Windows 10, as on every Windows 11) |
| Machine | GitHub-hosted runner `windows-2025`, image `win25-vs2026` 20261213.340.1 | GitHub-hosted runner `windows-11-arm`, image `win11-vs2026-arm64` 20261213.244.1 |
| Fixed build, 150% monitor 3840 × 2160 | [windows-server-2025-x64](windows-server-2025-x64/) | [windows-11-arm64](windows-11-arm64/) |
| Fixed build, 150% monitor 1920 × 1080 | [windows-server-2025-x64-1080p](windows-server-2025-x64-1080p/) | not run |
| Package from `main` | [windows-server-2025-x64-before-fix](windows-server-2025-x64-before-fix/) | [windows-11-arm64-before-fix](windows-11-arm64-before-fix/) |
| Fixture | 39 entries: `Documents` with the issue's 8 reports, and 30 small notes so that the list scrolls | Same |

Each folder has the window captures, `replay.json` with every measurement,
`display-pair.json` (the monitor layout), `virtual-display.json` (the driver
and its signature) and `build.json` (the package and its hashes, or the
commit of the debug build). In `replay.json` the runner's profile folder is
written as `%USERPROFILE%` and the title of the runner's own console window
as `(runner console)`.

### Monitors

The runners have one display, a 1920 × 1080 Hyper-V monitor. The second
monitor comes from the
[Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver)
(MIT license), release 26.12.3, an IddCx user-mode display driver. Its
`MttVDD.cat` and `MttVDD.dll` are signed by SignPath Foundation (issuer
GlobalSign GCC R45 CodeSigning CA 2020, thumbprint
`3CF8CF26D8BA266C3A483AB7D26D4A818E317D76`). The packages are
`VirtualDisplayDriver-x64.Driver.Only.zip` (SHA-256
`9238068c6288e05445381e7bfb111d71e1a554d44f5f9293d5156d181c83c066`) and
`VirtualDisplayDriver-ARM64.Driver.Only.zip` (SHA-256
`7cab01391c58219fd37d04d01114a1f9b55241c321b3b0b074ffbaa3868c2274`).
[`add_windows_virtual_display.ps1`](../../scripts/add_windows_virtual_display.ps1)
checks the hashes and signatures and installs the driver with `pnputil`, on
the runner only; the runner is discarded after the job. The driver is not
part of ArcForge and ArcForge does not ship it.

[`set_windows_display_pair.ps1`](../../scripts/set_windows_display_pair.ps1)
then arranges the monitors: the Hyper-V monitor at 100% (96 DPI) as the
primary on the left, and the virtual monitor at 150% (144 DPI) to its right,
3840 × 2160 or 1920 × 1080 pixels. On a 1920 × 1080 monitor at 150%, the
main window scaled from the 100% monitor does not fit, so that run also
covers the shrink. The appearance is Light, the runner default. The x64
image runs in Test Mode, as the watermark in its desktop captures shows; the
replay does not change that.

[`check_windows_monitor_moves.ps1`](../../scripts/check_windows_monitor_moves.ps1)
makes the fixture with the issue's commands, starts ArcForge and replays the
steps with `SendInput` pointer drags on the title bar and the frame edge and
`SendInput` keys. It turns on "Show window contents while dragging" and
closes the first-sign-in windows that take the foreground. It reads frames,
DPI, rows, the File heading and menus through UI Automation and Win32.
After every move it lists every change of DPI and frame, sampled during
the drag and for 1.5 seconds after the release. As the standard to match,
it opens a plain per-monitor-aware Win32 window on the same monitor and
compares its caption buttons with ArcForge's. On the ARM64 image the
original probe blocked the WSL setup console, which can take the
foreground during the drag. The [replay template](windows-workflow.yml)
leaves permissions on system executables unchanged.

The window images are screen captures of the window's visible frame,
including the title bar, the caption buttons and any open menu, without
the shadow, at the monitor's own scale. The `*-desktop-*.jpg` images are
captures of both monitors reduced to 1440 pixels wide
and re-encoded as JPEG at quality 60. They show where the window is and
leave the runner's console unreadable. The window PNGs are unaltered.

The [baseline run](https://github.com/stokaro/arcforge/actions/runs/50571260251)
tested the Windows packages from CI run 50488198367. The
[comparison run](https://github.com/stokaro/arcforge/actions/runs/50574700204)
tested the same gestures on a debug build of
[`ca206c7e2`](https://github.com/stokaro/arcforge/commit/ca206c7e21f51138a9f6349b981d190bcbd4f22b)
and a control build of `603e1ca2d` with only the winit fix. Both used Rust
1.100.1. The source of the app, its crates, vendored code and lockfile
matched the display changes when the captures were recorded. Compare
the reports below with the captures from the packaged build.

### Results of the packaged build

Steps 4, 5, 7 and 10 failed on both architectures:

| Step | Result |
| --- | --- |
| 4 | The DPI changed 8 times during the drag and after the release. On x64 the window ended at 96 DPI, mostly on the 150% monitor, at 765 × 492 pixels, below ArcForge's minimum size, with columns cut off ([05](windows-server-2025-x64-before-fix/05-main-on-150.png)). On ARM64 it ended on the 100% monitor at 1154 × 741 ([05](windows-11-arm64-before-fix/05-main-on-150.png)). |
| 5 | The window did not take the 150% sizes. On x64 the File heading stayed 24 pixels high and rows 24 pixels apart. On ARM64 the heading was 30 pixels high and the caption buttons 220 × 41 at 96 DPI, where a standard window there has 146 × 30. |
| 7 | Win+Shift+Left left the window on the 150% monitor ([x64](windows-server-2025-x64-before-fix/07-main-back-on-100.png)). |
| 10 | The Preview window did not go back to the 100% monitor with Win+Shift+Left; on x64 it also kept its 100% size on the 150% monitor (777 × 568). Settings passed. |

On x64 the File menu of step 6 also opened 82 pixels left of its caption,
and the drop of step 8 snapped the window to the left half of the 150%
monitor, both with the window still at the wrong scale.

The cause is in winit 0.30, which draws ArcForge's windows. On
`WM_DPICHANGED` it ignores the rectangle Windows suggests, keeps the
window's logical size and moves it until it overlaps the monitor the window
is leaving. Most of the enlarged window is then on that monitor, so Windows
changes the scale back inside the same call, and the window ping-pongs
between the scales. Winit also adds a standard caption to the window size,
which ArcForge's title band already draws in the client area, so the window
grew at every change. ArcForge's size keeper then shrank the window for the
monitor it was only crossing.

The [pinned winit patch](../../docs/reference/winit.md) uses the rectangle
Windows supplies on `WM_DPICHANGED` and measures the window's real frame.
It applies to the workspace, Settings and Preview. ArcForge defers fitting
an oversized window until the move ends and the monitor and scale have
stayed the same for 300 ms.

The 1080p control run shows why both changes matter. With only the winit
patch, the DPI switched three times during one drag. With the delay it
switched once, from 96 to 144. The earlier script recorded the problem
in `replay.json` and returned success. The current script preserves the
report and fails if any problem is recorded or any step is missing.

### Results of the fixed build

Both architectures and both sizes of the 150% monitor passed every step
with no problem recorded; x64 and ARM64 gave the same sizes. Frames are in
physical pixels.

| Step | What the replay did | 150% monitor 3840 × 2160 (x64 and ARM64) | 150% monitor 1920 × 1080 (x64) |
| --- | --- | --- | --- |
| 1 | Start on the 100% monitor, open the fixture with Ctrl+O through the Open dialog | Started on the 100% monitor, frame 1282 × 801, client 1280 × 800 | Same |
| 2 | Expand `Documents`, select `Report number 1…`, Inspector on | Inspector shows "Entry 1" | Same |
| 3 | Capture on the 100% monitor | [x64](windows-server-2025-x64/03-main-on-100.png), [ARM64](windows-11-arm64/03-main-on-100.png): caption buttons 146 × 30 like the standard window, File heading 24 pixels high, rows 24 pixels apart | [03](windows-server-2025-x64-1080p/03-main-on-100.png): same |
| 4 | Drag by the title bar onto the 150% monitor and release | One change of DPI, 96 to 144, while crossing; frame 1926 × 1203, client 1922 × 1201 (1.5 times), all of it on the 150% monitor; no change in the 1.5 s after the release | One change of DPI, to a 1926 × 1203 frame; 345 ms after the release ArcForge shrank the window once to 1732 × 974 to fit the monitor |
| 5 | Capture on the 150% monitor | [x64](windows-server-2025-x64/05-main-on-150.png), [ARM64](windows-11-arm64/05-main-on-150.png): caption buttons 220 × 44 like the standard window, File heading 36 pixels high, rows 36 pixels apart | [05](windows-server-2025-x64-1080p/05-main-on-150.png): same, 19 rows visible |
| 6 | Drag the right edge 300 pixels narrower and back, select `Report number 2…`, scroll the list with the wheel, Alt+F, Escape | [06a](windows-server-2025-x64/06a-main-narrower-on-150.png); the list scrolled from `Documents` to `Report number 5…` with `Report number 2…` still in the Inspector; the File menu opened at 144 DPI 6 pixels below its caption, left edges aligned ([x64](windows-server-2025-x64/06b-file-menu-on-150.png), [ARM64](windows-11-arm64/06b-file-menu-on-150.png)) | The File menu is taller than this monitor at 150% (720 effective pixels), so Windows showed it from the top of the monitor, over its caption, with scroll arrows, as it does for any menu that does not fit ([06b](windows-server-2025-x64-1080p/06b-file-menu-on-150.png)); the rest as on the larger monitor |
| 7 | Win+Shift+Left, capture | One change of DPI to 96; frame 1282 × 801, the size before step 4; first row still `Report number 5…`; rows 24 pixels apart ([x64](windows-server-2025-x64/07-main-back-on-100.png), [ARM64](windows-11-arm64/07-main-back-on-100.png)) | 1153 × 648, the shrunk size at 100% ([07](windows-server-2025-x64-1080p/07-main-back-on-100.png)) |
| 8 | Drag to straddle both monitors, release, capture | One change of DPI to 144, the scale of the monitor with most of the window (1,634,877 pixels on the 150% monitor, 498,960 on the 100% one); the window stays usable ([x64](windows-server-2025-x64/08-main-straddling.png), [desktop](windows-server-2025-x64/08-desktop-straddling.jpg); [ARM64](windows-11-arm64/08-main-straddling.png), [desktop](windows-11-arm64/08-desktop-straddling.jpg)) | One change to 144, 1733 × 974 ([08](windows-server-2025-x64-1080p/08-main-straddling.png), [desktop](windows-server-2025-x64-1080p/08-desktop-straddling.jpg)) |
| 9 | Drag onto the 150% monitor, Alt+F4, start again | Reopened on the 100% monitor at 96 DPI, frame 1283 × 802, the size it closed with ([x64](windows-server-2025-x64/09-main-after-restart.png), [desktop](windows-server-2025-x64/09-desktop-after-restart.jpg); [ARM64](windows-11-arm64/09-main-after-restart.png)) | Reopened on the 100% monitor at 1155 × 649 |
| 10 | Settings (Ctrl+Comma) and the detached Preview (Space on a row): drag to the 150% monitor, then Win+Shift+Left | Settings 755 × 538, 1079 × 891 at 150%, 755 × 538 back; Preview 782 × 572, 1176 × 860 at 150%, 782 × 572 back; one change of DPI on each move ([x64](windows-server-2025-x64/10-preview-2-on-150.png), [Settings](windows-server-2025-x64/10-settings-2-on-150.png)) | Same |

No text visible on one monitor was cut off on the other. Step 4 asks for a
recording only when something looks wrong; with the fix nothing did, and
the replay records the window's frame and DPI every 30 ms during the drag
instead. In step 9 Windows chooses where the window opens and ArcForge
restores only its size, so it opens on the primary monitor. The archive is
not reopened, as ArcForge does not reopen archives at launch.

On Windows 10 and other configurations with a standard frame, ArcForge
checks the GUI thread's move or resize state for the specific window before
starting the 300 ms wait. The replays above use the integrated title band.
The standard frame path still needs a desktop replay.

To repeat the check, copy [the template](windows-workflow.yml) into
`.github/workflows` on a probe branch and match its `push` trigger to
that branch. A push builds from source. When installed on the default
branch, the optional `ci_run` input selects a CI package instead. It uses
the three scripts above and
[`prepare_windows_capture_driver.ps1`](../../scripts/prepare_windows_capture_driver.ps1).

### Release replay

[Run 50609926065](https://github.com/stokaro/arcforge/actions/runs/50609926065)
tested the 0.2.0-dev portable packages from
[43996c983](https://github.com/stokaro/arcforge/actions/runs/50604099202).
The replay driver was `4f60e44ac533ab493ecfae9763e6dc5456b0229d`.
The same three virtual monitor pairs and OS builds in the table above passed
all ten steps without an Open retry. The deployment checks in the package
build are separate from these results.

| Runner | Second display at 150% | Frame at 150% | Back at 100% | After restart on the primary display |
| --- | --- | --- | --- | --- |
| Windows 11 ARM64 | 3840 × 2160 | 1926 × 1203 | 1282 × 801 | 1283 × 802 |
| Server 2025 x64 | 3840 × 2160 | 1926 × 1203 | 1282 × 801 | 1283 × 802 |
| Server 2025 x64 | 1920 × 1080 | 1732 × 974 | 1153 × 648 | 1155 × 649 |

Each crossing in step 8 changed DPI once. With the smaller display the
1733 × 974 frame extended below both screens, leaving 880 visible rows in
the capture. The Settings and Preview frames at 150% measured 1079 × 891
and 1176 × 860 pixels in every run. The linked images in the earlier table
show the debug build. Each release artifact has its own `package.json`,
`moves/replay.json` and 13 PNG frames.

## What stays unverified

- Text and icon sharpness on real panels: a Retina display, a 1× monitor and
  a 150% monitor. The captures prove the scale ArcForge draws at, not how a
  panel shows it.
- Real cables and adapters, and displays connected or removed while
  ArcForge runs.
- Intel Macs. The macOS replays ran on Apple silicon only.
- A 175% monitor. The Windows replays used 100% and 150%.
- Windows 10, where ArcForge has no title band.
- A recording of each drag. The replays record the window's frame and scale
  every few milliseconds instead.
