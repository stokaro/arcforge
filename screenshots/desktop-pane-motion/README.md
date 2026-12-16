# Desktop pane motion

Files and Inspector follow the desktop animation preference. These scenes exercise the toolbar in a running archive window for [#334](https://github.com/stokaro/arcforge/issues/334). [KDE pane motion](../kde-pane-motion/README.md) records the equivalent Plasma test.


## Pane and selection replay coverage

This index maps the original inputs, composed frames, and measured traces
for [#478](https://github.com/stokaro/arcforge/issues/478). Each source records
its own application revision and display conditions. Set the desktop motion
preference in the system, drag both dividers through collapse before release,
reverse the same press, and check original-width restoration. In the loaded
Outline, release both marquee drags outside the window and observe that the
rows and selection stop changing.

| Desktop | System motion from the normal toolbar | Held collapse, reversal, and restore | Selection and autoscroll after release |
| --- | --- | --- | --- |
| macOS 26 ARM64 | Hosted Retina traces record both settings and both panes. Reduce Motion reached the endpoints with zero intermediate positions. Enabled motion reached the endpoints, with composition holds described in the traces. [Corrected hosted Retina replay](#corrected-replay-on-hosted-retina) | [Both held reversals at 1×](../sidebar-resize/README.md#reversing-a-held-drag-on-either-divider), [width restoration](../sidebar-resize/README.md#reverse-the-same-held-drag-on-desktop-dividers), and [held resize at hosted 2×](#corrected-replay-on-hosted-retina) | [Both releases and stable later samples](../desktop-marquee/README.md#macos-26-arm64) |
| Windows 11 ARM64 | At 120 DPI in both appearances, 16 disabled transitions used the two endpoints. Eight enabled transitions showed four to seven intermediate widths. [Frames and measurements](../desktop-marquee/README.md#windows-11-arm64-at-125-percent) | [Both panes, 120 DPI](../sidebar-resize/README.md#windows-11-arm64-at-125-percent) | [Both releases, 800 ms stability at 120 DPI](../desktop-marquee/README.md#windows-11-arm64-at-125-percent) |
| GNOME Shell Wayland | At 1×, the Settings portal reported disabled, enabled, and disabled again. The enabled traces showed 18 to 23 distinct widths. [Composed motion frames and trace](../desktop-menu-keyboard/README.md#gnome-shell-wayland) | [Both panes, 125% Wayland output](../sidebar-resize/README.md#reverse-the-same-held-drag-on-desktop-dividers) | [Both releases, 40 and 39 selected rows](../desktop-menu-keyboard/README.md#gnome-shell-wayland) |
| Plasma Wayland | At 1×, factor `1` produced 13 to 14 distinct widths per transition. At factor `0`, only the endpoints appeared. [Composed frames and settings traces](../kde-pane-motion/README.md#empty-startup-on-plasma-wayland) | [Both panes, 125% Wayland output](../sidebar-resize/README.md#held-reversal-on-plasma-wayland-at-125) | [Both releases, unchanged client a second later](../plasma-wayland/README.md#rectangle-selection) |

The current macOS investigation pairs each rendered width with the first
composed frame that contains it. A hosted Inspector opening returned from
Metal present in about 1 ms and appeared in the capture stream 466 ms later.
[Paired widths and original compositor trace](macos-retina-frame-identity/README.md)

The [P1 closeout replay](../parity-replay-2x/README.md) repeated all three
columns on one candidate: macOS 26 on a virtual 2× display with Reduce Motion
on and off, Windows 11 ARM64 at 150% and Windows Server 2025 x64 at 96 DPI with
client-area animation off and on, and nested GNOME Shell and Plasma Wayland at
2× with the desktop motion setting off and on. Hosted runners have no physical
Retina panel, so the cursor-to-divider cadence a person sees on one is the
manual check [#693](https://github.com/stokaro/arcforge/issues/693).

## GNOME 46 on X11, ARM64

The composed frames include the GNOME Shell panel and native window chrome. Ubuntu 24.04 ARM64 ran GNOME Shell 46.0, Mutter 46.2, the GNOME Settings portal backend 46.2, and Xvfb 21.1.12 with software OpenGL. The display was 1600 × 1000 at 1× and the ArcForge client was 1280 × 800 in light appearance. The session ran as a disposable desktop user.

The [ARM64 bundle](https://github.com/stokaro/arcforge/actions/runs/46861420974/artifacts/15593793932) has source `b81fa90bc651cede78e69fa760d271ec1bf52bfc`. Its tree `7a2be1585e375b224cb748b7ca6f5bc49f0fca50` matches main `ebe4ae3106ba18976e2de0f4a99bc0b5cc1009c3`. Generate the public archive with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`. Fixture SHA-256 `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.

1. Run a GNOME Shell X11 session with the GNOME backend selected for `org.freedesktop.impl.portal.Settings`. Use `gnome-shell --x11 --replace --force-animations` for this Xvfb scene so the software renderer can exercise animation. The GNOME Shell flag removes the software-rendering inhibition. The desktop preference still selects the effective value. [GNOME Shell animation gating](https://github.com/GNOME/gnome-shell/blob/46.0/js/ui/main.js#L947-L990) · [GNOME Settings portal](https://github.com/GNOME/xdg-desktop-portal-gnome/blob/46.2/src/settings.c#L395-L415)
2. Set `gsettings set org.gnome.desktop.interface enable-animations false`, launch ArcForge with the fixture, and exit Overview. Confirm the effective value with `org.freedesktop.portal.Settings.ReadOne` for `org.gnome.desktop.interface` / `enable-animations` at `/org/freedesktop/portal/desktop`.
3. Use XTEST mouse clicks on Files and Inspector to close and reopen each pane. The script sampled the rendered divider on client row 680, about every 4 ms. Repeat with `true` and then `false` while the archive remains open, waiting for the public portal to report each new value. The other pane's divider stays fixed.

The [divider trace](gnome-x11-arm64/divider-trace.json) records eight disabled transitions with only the starting and ending widths. The four enabled transitions showed 43–45 different widths and reached their endpoints about 250–256 ms after the click.

| Composed frame | Visible state | PNG SHA-256 |
| --- | --- | --- |
| [Files hidden](gnome-x11-arm64/01-files-hidden-with-motion-disabled.png) | The archive fills the space vacated by Files, with Inspector still open. | `31f74b50a15da7025365dd120f6d47ca91b4d302541d80a6e867a533bfa5cb5e` |
| [Inspector in motion](gnome-x11-arm64/02-inspector-during-enabled-motion.png) | After the live change, the archive expands and the moving divider clips the Inspector at its pinned edge. | `98d06cf090a1cf963e8804f56392dcefd4430824c732d5589385d93d836c1025` |

## Windows Server 2025 x64

The composed frames include the ArcForge title band and Windows caption buttons. The GitHub-hosted desktop ran Windows Server 2025 build 26100 at 96 DPI, with an ArcForge frame of 902 × 572 pixels in light appearance. The [focused run](https://github.com/stokaro/arcforge/actions/runs/46873262378) used the x64 development bundle from the same `b81fa90bc651cede78e69fa760d271ec1bf52bfc` source as the GNOME capture. The bundle hash is `e0f1d208f5f36bcaae9c2ec27c5d826170ea70c2887ebdc2093efbcbf753ffe5`. The trace's `source_commit` identifies the harness checkout. The runner verified the executable's bundle identity before launching it.

1. Use the isolated Windows workflow described in [Native GUI capture](../../docs/native-captures.md). The harness generates `marquee-demo.zip` with `python scripts/generate_ui_fixture.py marquee-demo.zip --long-outline`, opens it in Outline, then tests dragging with the pointer outside the window. Fixture SHA-256 `75e4b65a7d2c9844fc4df4702ce951a3b9731d57d2f2258881edccfb24331aaa`.
2. Leave the selection in place. The harness resolves Files and Inspector through Windows UI Automation, clicks each control with `SendInput`, and measures the dividers from the composed desktop. It runs with the session's client-area animation setting disabled, enabled, and disabled again, then restores the original value.

The [divider trace](windows-x64/divider-trace.json) records eight disabled transitions with only the start and end widths, reaching the first changed frame in 46–124 ms. The four enabled transitions showed three to six intermediate widths and ended in 270–316 ms. The opposite divider stayed fixed throughout.

The [initial ARM64 diagnostic run](https://github.com/stokaro/arcforge/actions/runs/46874244248) could not activate the window. The isolated desktop replay below verifies motion on ARM64.

| Composed frame | Visible state | PNG SHA-256 |
| --- | --- | --- |
| [Files hidden](windows-x64/01-files-hidden-with-motion-disabled.png) | Inspector remains fully visible and the outline fills the available width. | `49faf0cfa6a9ae1ea5a60ddbd20d9b8847c19e3e53ae8ec86400eb5926e81be2` |
| [Inspector in motion](windows-x64/02-inspector-during-enabled-motion.png) | The divider has moved toward the right side of the window and clips the closing Inspector. Files stays open at its original width. | `d0848a5ee73dfe2dde2e7f5c9c4d95fb111fff76862d048008a297b254caf0ef` |

## Windows 11 ARM64

The [marquee and pane replay](../desktop-marquee/README.md#windows-11-arm64)
used the packaged main application on Windows 11 build 26200, in light
appearance at 96 DPI. Native pointer clicks closed and reopened Files and
Inspector with an archive open and a 47-entry selection. The observer changed
the Windows client-area animation setting while ArcForge was running and
restored it and the original input desktop afterward.

All 12 [transitions](../desktop-marquee/windows-11-arm64/marquee.json)
reached their expected endpoints. Eight disabled transitions reached the end
width on the first observed changed frame, at 49 ms. Four enabled transitions
each showed seven intermediate widths and reached their endpoints in
270–336 ms. The opposite pane's edge stayed fixed in all recorded frames.

| Composed frame | Visible state |
| --- | --- |
| [Files hidden with animation disabled](windows-11-arm64/01-files-hidden-with-motion-disabled.png) | The archive view uses the recovered width. The Inspector and the selection are visible. |
| [Inspector closing with animation enabled](windows-11-arm64/02-inspector-during-enabled-motion.png) | The Inspector is clipped at the moving divider. Files stays at its original width. |

This replay covers toggling from the toolbar with a loaded document.
The [125 percent replay in light and dark](../desktop-marquee/README.md#windows-11-arm64-at-125-percent)
also verifies the 12 toolbar transitions per appearance, both outside releases,
and restoration of the system animation and display settings. The
[held divider replay at the same scale](../sidebar-resize/README.md#windows-11-arm64-at-125-percent)
covers collapse, reversal in the same press, and original-width restoration
in the empty workspace.

## Files row labels during closure on GNOME Wayland

Ubuntu 24.04.5 ARM64 ran GNOME Shell 46.0 and Mutter 46.2 with Xwayland
disabled and software rendering. The original, composed images include
the window and desktop chrome at 1600 × 1000 pixels and 96 DPI. Both
builds use the 1040 × 700 light workspace and a 220-point Files pane.

The control is `58435a5c90d203fab01c7485d9974903fa48c0af` and the
fix is `732d806548df14dd50353bd5003dbc2aa8a86022`. Build each in the
Linux session using the pinned Rust 1.100.1 and
`CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`.
The original [Linux CI failure](https://github.com/stokaro/arcforge/actions/runs/47225752670/job/144679726449)
also reproduced on this machine. The complete Linux `arcforge-ui-egui`
test suite passed after the change with 437 passed and two ignored.

Start the nested Shell with `--force-animations` and confirm that the
GNOME Settings portal returns true for `enable-animations`. Launch with
fresh portable preferences and a temporary home. Create a folder named
Sample folder and pin it with the display label Sample location for
archive drafts. Press Ctrl+B and sample the divider during the close.
Press Ctrl+B again and confirm that it returns to its starting position.

| Composed frame | Divider x | Visible result |
| --- | --- | --- |
| [Files open](gnome-wayland-files-labels/01-open.png) | 418 | The Home count is visible and the long pinned name is shortened to fit. |
| [Control in motion](gnome-wayland-files-labels/02-control-closing.png) | 322 | Home becomes `H...`. The pinned label gains an earlier ellipsis and the count moves with the divider. |
| [Fixed in motion](gnome-wayland-files-labels/03-fixed-closing.png) | 320 | Home keeps its label. The pinned name is revealed only up to the moving edge and the count stays in its original position beyond that edge. |

The [control](gnome-wayland-files-labels/control.json) and
[fixed](gnome-wayland-files-labels/fixed.json) reports record the measured
positions in the 1600-pixel desktop. The macOS ARM64 workspace gate passed,
including the anchored-layout test. Native Windows and macOS frames of
this transition have yet to be captured from these builds.

## macOS Retina from the empty workspace

The [checksum-verified ARM64 development package](https://github.com/stokaro/arcforge/actions/runs/47620050121/artifacts/15976110593)
from main `1e46f936` ran on hosted macOS 26.7.2 (25G332). An isolated
virtual display reported 2× backing scale. The 1040 × 660 point ArcForge
window started without an archive, with separate portable preferences and
both panes open. The runner set Reduce Motion through Accessibility
settings, checked the effective value in a fresh process, and restored the
original setting after each job. [Display measurement](macos-retina-empty/display.json) ·
[Preference record](macos-retina-empty/preferences.txt) · [Package manifest](macos-retina-empty/BUILD-INFO.json).

The observer locates each native AppKit toolbar button by its accessibility
bounds, delivers Quartz pointer input, and measures both divider positions
from timestamps and complete frames in ScreenCaptureKit. The
[probe source](https://github.com/stokaro/arcforge/tree/804aa7268d9302721dfac90cbbbcb2cf49483c0e)
contains the display setup, setting controls, and measurement procedure.
The detector tracks the visible hairline away from the outer four points
of the window. A zero width in the trace means that it found no hairline
in its scan. The capture records presentation timestamps and the later
callback delivery time separately.

| Observed state | Result | Original evidence |
| --- | --- | --- |
| Reduce Motion on | Files and Inspector reached both endpoints and restored 220 and 360 points. The observer saw zero intermediate positions. The opposite divider stayed fixed across all four transitions. | [Measurements](macos-retina-empty/01-reduced-motion.json) · [Capture artifact](https://github.com/stokaro/arcforge/actions/runs/47624631082/artifacts/15976818984) |
| Reduce Motion off, first replay | Files closed through two sampled intermediate positions, with 105 ms between changed frames. The harness stopped at its three-position check. | [Measurements](macos-retina-empty/02-animated-sidebar.json) |
| Reduce Motion off, observer timing replay | Files closed with one and reopened with four observed intermediate positions. Inspector closed with two. The largest changed-position interval was 171 ms on Files close. The observer did not confirm the Inspector reopen after the click. | [Measurements](macos-retina-empty/03-animated-observer-timing.json) · [Capture artifact](https://github.com/stokaro/arcforge/actions/runs/47625143165) |

In the last replay, acquiring the screen buffer took 59.33 ms at p95
and reached 555 ms. Pixel analysis took 0.16 ms of thread CPU at p95.
These intervals record what the hosted observer received. Attribution
of the visible pauses and verification on a physical Retina display
remain open in [#478](https://github.com/stokaro/arcforge/issues/478).

### Replay without still captures between clicks

All eight transitions reached the expected widths in the
[final comparison](https://github.com/stokaro/arcforge/actions/runs/47625402754/artifacts/15977885569).
The opposite divider stayed at its initial position throughout. Excluding
samples presented before mouse-up gives the following composition results.
The images below are original 2080 × 1320 native-window captures taken
outside the recording interval to keep the caption controls visible.

| Toolbar action | Intermediate positions with Reduce Motion on | Positions with it off | Largest interval between changed frames with it off |
| --- | ---: | ---: | ---: |
| Close Files | 0 | 2 | 218 ms |
| Open Files | 0 | 3 | 219 ms |
| Close Inspector | 0 | 3 | 43 ms |
| Open Inspector | 0 | 1 | 25 ms |

This run failed the enabled-motion check. Files close and Inspector open
each fell below the observer's three-position check. During that case,
buffer acquisition took 60.24 ms at p95 and analysis used 0.15 ms of thread
CPU at p95. These readings measure the hosted capture path. The physical
Retina motion requirement remains open.

| Reduce Motion | Empty workspace before the test | After both panes reopen | Measured frames |
| --- | --- | --- | --- |
| On | [Initial](macos-retina-empty/reduce-motion-true/01-empty-window.png) | [Restored](macos-retina-empty/reduce-motion-true/02-restored-window.png) | [Trace](macos-retina-empty/reduce-motion-true/motion.json) |
| Off | [Initial](macos-retina-empty/reduce-motion-false/01-empty-window.png) | [Restored](macos-retina-empty/reduce-motion-false/02-restored-window.png) | [Trace](macos-retina-empty/reduce-motion-false/motion.json) |

### Confirmation using the host presentation clock

The [confirmation replay](https://github.com/stokaro/arcforge/actions/runs/47625722165/artifacts/15977422028)
used the same packaged application and window size. The
[observer revision](https://github.com/stokaro/arcforge/tree/d592baa9eb3602fe282ff8a04506945871518e20)
uses the host clock for mouse-up, includes only later presentation times,
and reports callback delivery separately. It restored the original
system preference. Each disabled transition showed zero intermediate
positions. The files with the original measurements are
[Reduce Motion on](macos-retina-empty/presentation-reduce-motion-true.json)
and [Reduce Motion off](macos-retina-empty/presentation-reduce-motion-false.json).

| Toolbar action with Reduce Motion off | Observed intermediate positions | Largest interval between changed frames |
| --- | ---: | ---: |
| Close Files | 5 | 122 ms |
| Open Files | 6 | 52 ms |
| Close Inspector | 4 | 538 ms |
| Open Inspector | 3 | 43 ms |

The job passed the preference and width checks. During the 538 ms interval,
20 complete frames retained the Inspector divider at 274.5 points before
it advanced to 53.5 points. The longest pixel-buffer acquisition in that
interval took 42.1 ms. The repeated positions establish a hold in the
captured composition. Whether the app, the hosted renderer, or scheduling
caused the hold, and whether it is visible on physical Retina, remain open.

### Matching composed frames to the application layout

The [frame identity replay](macos-retina-frame-identity/README.md) connects
each observed first pane change to the width laid out by the application.
In the slowest traced Inspector opening, the Metal present call returned
in 1.1 ms. ScreenCaptureKit still saw the preceding surface for 18 complete
frames before observing the submitted frame 466 ms after the call returned.


### First capture on physical Retina

A clean macOS ARM64 package at `67cb3452` ran on physical macOS 27.2.1
(26B131) with a 2× Retina display reporting 120 Hz. The package includes the
AppKit changes merged in #632. The native toolbar replay used an empty
1040 × 660 pt window. The loaded 994 × 676 pt window used the synthetic
`Pane Motion.zip` with 120 numbered UTF-8 text entries. The source ZIP kept
its original bytes in both runs. [Package build](https://github.com/stokaro/arcforge/actions/runs/48032399631)

The observers use Quartz input and timestamped ScreenCaptureKit frames.
The [toolbar observer](https://github.com/stokaro/arcforge/blob/d592baa9eb3602fe282ff8a04506945871518e20/scripts/probe_macos_empty_motion.swift)
and [divider observer](https://github.com/stokaro/arcforge/blob/9fc460c4311f17a2e05d5bca955650cbaa6d9987/scripts/check_macos_loaded_divider_motion.swift)
were run locally with a manually selected Reduce Motion setting, a portable
application profile, and explicit checks for a Retina display and capture
permissions. Times in the reports are relative to the first presented
frame in each report.

| Physical operation | Reduce Motion off | Reduce Motion on |
| --- | --- | --- |
| Close and reopen Files | 12 and 13 intermediate widths. Longest changed-frame interval 22.15 ms. | Zero intermediate widths in both directions. |
| Close and reopen Inspector | 13 intermediate widths in each direction. Longest changed-frame interval 22.86 ms. | Width stayed at 360 pt after the toolbar click. The reopen step did not run. |
| Reverse a held Inspector drag | 113.5 pt of measured edge travel. Longest changed-edge interval during input 49.65 ms. | 119.5 pt of measured edge travel. Longest changed-edge interval during input 49.31 ms. |
| Reverse a held Files drag | The replay's starting coordinates missed the divider. | The replay's starting coordinates missed the divider. |

[Toolbar, motion off](macos-retina-physical/reduce-motion-off-toolbar.json) ·
[Toolbar, motion on](macos-retina-physical/reduce-motion-on-toolbar.json) ·
[Held drags, motion off](macos-retina-physical/reduce-motion-off-held-drag.json) ·
[Held drags, motion on](macos-retina-physical/reduce-motion-on-held-drag.json)

During the held Inspector drags, the distance from the table edge to the
first blue tab pixels was about 30 pt at rest and about 22–23 pt at narrower
Inspector widths. In both runs the change recurred at the same widths.
The divider capture reported zero dropped samples. The repeat uses the
measured Files divider position and the native Inspector menu shortcut.
Physical verification for [#478](https://github.com/stokaro/arcforge/issues/478)
remains open.


### Corrected replay on hosted Retina

The [native CI replay](https://github.com/stokaro/arcforge/actions/runs/48057229025/job/147445766392)
used the same ARM64 package and synthetic Pane Motion ZIP as the physical
trial. It verified the package checksum before launch and the fixture
checksum before and after the replay. The hosted macOS 26.7.2 (25G332)
display reported 60 Hz. Both ArcForge windows measured a 2× backing scale.
The observer checked both
Reduce Motion settings and restored the runner's initial setting.
[Package manifest](macos-retina-hosted-replay/BUILD-INFO.json) ·
[Display measurement](macos-retina-hosted-replay/display.json) ·
[Preference record](macos-retina-hosted-replay/preferences.txt)

In the 1040 × 660 pt empty window, the observer clicked the AppKit Files
toolbar control and used the AppKit Command-I menu shortcut for Inspector.
Both panes reached zero width and returned to their initial 220 and 360 pt.
The opposite divider stayed fixed throughout each transition.

| Action | Intermediate widths with Reduce Motion on | Intermediate widths with Reduce Motion off | Longest interval between changed frames with Reduce Motion off |
| --- | ---: | ---: | ---: |
| Close Files | 0 | 4 | 93.67 ms |
| Open Files | 0 | 7 | 42.87 ms |
| Close Inspector | 0 | 6 | 296.47 ms |
| Open Inspector | 0 | 6 | 70.56 ms |

In the loaded 994 × 676 pt window, both held drags moved the visible
divider through a reversal in each run. Files traveled 103–104 pt.
Inspector traveled 123.5 pt in each run. Both edges returned to their
initial positions and the observer reported zero dropped samples.
During Inspector close, the first visible width change arrived 379.4 ms
after the shortcut. During the 296.47 ms gap, 15 captured frames held the
divider at 94 pt. The longest pixel-buffer acquisition among those
frames was 17.67 ms. The repeated width locates the hold in the observed
composition. Cursor-to-divider cadence and both corrected runs on physical
Retina remain open for [#478](https://github.com/stokaro/arcforge/issues/478).

| Reduce Motion | Empty-window toggles | Loaded-window drags |
| --- | --- | --- |
| On | [Original trace](macos-retina-hosted-replay/reduce-motion-on-toggle.json) | [Original trace](macos-retina-hosted-replay/reduce-motion-on-drag.json) |
| Off | [Original trace](macos-retina-hosted-replay/reduce-motion-off-toggle.json) | [Original trace](macos-retina-hosted-replay/reduce-motion-off-drag.json) |

[Reproduction workflow](https://github.com/stokaro/arcforge/blob/e032d8920cd69aa03456873cd5e451efbeb073d7/.github/workflows/macos-retina-replay-648.yml) ·
[Original captures and logs](https://github.com/stokaro/arcforge/actions/runs/48057229025/artifacts/16165018582)

## View menu, shortcuts and toolbar after a restart

[Run 49727601670](https://github.com/stokaro/arcforge/actions/runs/49727601670)
used the packaged Apple silicon app from
[run 49722374506](https://github.com/stokaro/arcforge/actions/runs/49722374506)
at `0b909af443f0e68c4714177b988e7050ca4aa368`.
The [observer](https://github.com/stokaro/arcforge/blob/19678f137659f17b5116ad2f5e302c3df8fd8523/scripts/capture_macos_settings_activity.swift)
exercised the light and dark appearances on macOS 15.8.3 (24H241) and
26.7.3 (25G342). These 1024 × 768 full-display captures at 1× include
the menu bar, active window and Dock. The table links the original PNGs.

| Step | macOS 26, light | macOS 15, dark |
| --- | --- | --- |
| Select Notes.txt and open View | [Hide Sidebar](macos-26-light/01-hide-sidebar.png) | [Hide Sidebar](macos-15-dark/01-hide-sidebar.png) |
| Return to View with the Inspector hidden | [Show Inspector](macos-26-light/02-show-inspector.png) | |
| Quit with both panes hidden and launch again | [Both hidden](macos-26-light/03-restart.png) | |
| Restore each pane | [Both visible](macos-26-light/04-restored.png) | [Both visible](macos-15-dark/04-restored.png) |

To repeat, create `Field Notes.zip` with a single stored `Notes.txt`
containing `Example`. Set `ARCFORGE_CAPTURE_PANE_COMMANDS` to its absolute
path and `ARCFORGE_CAPTURE_APPEARANCE` to `light` or `dark`. Run the
[compiled observer](../../scripts/capture_macos_settings_activity.swift)
with the app bundle and an empty output directory. It uses the same
isolated preferences across both launches.

The selected row stayed selected through the View commands, Command-B,
Command-I and toolbar clicks. In each of the four runs its horizontal
edges moved from 190.31 and 680.09 points to 6 and 1018 with both panes
hidden. After relaunch the row still spanned 6 to 1018. Opening both
panes restored the edges to 190 and 680. The next launch starts without
a selection. The full-width table and the Inspector's return are visible
in the captures. The row measurements check settled layouts. The motion
traces above cover intermediate frames.
