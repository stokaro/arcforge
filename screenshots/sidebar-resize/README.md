# Side pane collapse and macOS Files scrollbar

## macOS 26 ARM64

The [native run](https://github.com/stokaro/arcforge/actions/runs/46881498047) built ArcForge with the normal Glow backend and the production source from `19032f0daa8649579daff9619f58ef69b5186ff1`. The checkout `315813424b0eb06b34cd8f6548441a3a45c21b06` adds the isolated [fixture and capture workflow](https://github.com/stokaro/arcforge/blob/315813424b0eb06b34cd8f6548441a3a45c21b06/.github/workflows/macos-sidebar-visual.yml). The 944 × 628 composed images are macOS 26.7.2 (25G332), 1×, light appearance, with native toolbar and caption buttons. There is no open archive.

1. Use a fresh portable settings directory with Files at 230 pt, Inspector at 300 pt, and 32 synthetic pinned folders named `Saved folder 01` through `Saved folder 32`.
2. Move the pointer across the Files rows without touching the scrollbar. Capture the idle thumb. Move onto the thumb and capture once hover settles.
3. Place the pointer on the Files divider at x = 230 pt and drag it to x = 120 pt. Hold the button while the pane finishes closing. Capture before mouse-up. The Inspector divider remains in place.

The [measurement report](macos-26/sidebar.json) records the hover and rest widths and the pointer position at collapse. The [full CI artifact](https://github.com/stokaro/arcforge/actions/runs/46881498047/artifacts/15601619987) contains the original files.

| Composed frame | Visible state | PNG SHA-256 |
| --- | --- | --- |
| [Idle](macos-26/01-idle.png) | Neutral 6 pt thumb with a transparent track. | `ae16dd9e4bb7b8104fb1cdfafc9e6d6bdbb5541b17f7e44af8ba43ed9f5f23ad` |
| [Hovered](macos-26/02-hovered.png) | An 11 pt thumb over the translucent track. | `59eeb2ef3f07b8fe01cc2d565e45b903e85c3ed53445af4f59b3ff51a2863421` |
| [Collapsed while held](macos-26/03-collapsed-while-held.png) | Files is closed while the pointer is still 120 pt from the window edge. | `13be41787aa8f44a1eb8307e7df116c50553f7e088bd32e7b7826436ebcdbc6e` |

The workspace regression exercises both pane dividers at ordinary and compact widths, including reopening.

### Files scroll beneath the titlebar

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47893571959)
uses the same macOS 26 package as the [material check](../macos-sidebar-material/README.md#system-background-in-the-native-split-view).
The AppKit window measures 900 × 660 pt on a hosted 2× Retina display.
The original 1800 × 1320 pixel frames include the native window controls.
The runner kept its system Reduce Transparency preference enabled.

| Appearance | At rest | After real scroll input |
| --- | --- | --- |
| Light | [Frame](macos-files-titlebar-underlap/01-light-at-rest.png) | [Frame](macos-files-titlebar-underlap/02-light-scrolled.png) |
| Dark | [Frame](macos-files-titlebar-underlap/03-dark-at-rest.png) | [Frame](macos-files-titlebar-underlap/04-dark-scrolled.png) |

The driver creates 64 pinned folders in an isolated profile, verifies
window focus and pointer ownership, and sends precise Quartz scroll events
inside Files. Rows and icons fade into the titlebar as they pass the stationary
Files heading. The first scroll changed 411 pixels in the sampled light
titlebar area and 455 in the dark area. The scope test in
[side_pane.rs](../../crates/ui-egui/src/side_pane.rs) covers the separate
input bounds. [Driver and fixture](https://github.com/stokaro/arcforge/blob/4ac33a9eaf3a92bb39a510d4a440ef10961e9c6f/.github/workflows/macos-files-underlap-474.yml)

### Fixed-width Files scrollbar

The [native run](https://github.com/stokaro/arcforge/actions/runs/47004151574)
built application source `d2188d45a1facce13456c435f9f652acee139b81` with the
normal Glow backend using `cargo build --locked --target aarch64-apple-darwin -p arcforge`.
It produced composed 944 × 628 images with the native window controls on
macOS 26.7.2 (25G332), ARM64, at 1× in the Light appearance. The
[probe checkout](https://github.com/stokaro/arcforge/tree/6bdb6d9e1d3f1dbabfb6d2e6160aa11beae15542)
adds only the workflow and driver to that application source.

1. Use the same portable settings and 32 synthetic pinned folders as the
   first capture. Set the isolated runner to overlay scrollbars.
2. Move the pointer across the list away from the thumb, then move onto the
   thumb at y = 245 pt and allow its contrast to settle.
3. Hold the primary button on the thumb and move to y = 305 pt. Capture
   before releasing and compare the thumb width and track with the preceding
   frames.

The thumb measures 6 pt in all three frames. Its top moves from 93 to
153 pt under the held pointer, and the exposed track matches its surrounding
background. The idle frame shows a tooltip for a synthetic fixture folder.
[Measurements](macos-files-scrollbar-width/sidebar.json) · [Raw artifact](https://github.com/stokaro/arcforge/actions/runs/47004151574/artifacts/15670733662)

| Composed frame | Result |
| --- | --- |
| [Idle](macos-files-scrollbar-width/01-idle.png) | Neutral 6 pt thumb. |
| [Hovered](macos-files-scrollbar-width/02-hovered.png) | Higher contrast at the same width. |
| [Dragged](macos-files-scrollbar-width/03-dragged.png) | The list scrolls and the thumb stays 6 pt wide. |

This replay covers the macOS overlay path. The persistent-scroller gutter
is covered by the renderer regression. The Windows and Linux captures in
this document predate this change to the macOS scrollbar.

### Files divider during live resize

The [native resize run](https://github.com/stokaro/arcforge/actions/runs/46904908774)
built and launched the normal Glow application on macOS 26.7.2 (25G332),
ARM64, at 1×. It used the same light fixture and empty archive workspace
as above. The build source is `ec2c87757a1890b3a6c84e497b1e12cc9aa77528`.
The [probe checkout](https://github.com/stokaro/arcforge/tree/25c5fed19ac5bc7fd3748abf09499895f2fea640)
adds only the workflow and driver to that checkout.

1. In the 944 × 628 window, grab the Files divider alongside the Files
   heading, above the scrolling list. Hold the button while moving inward
   to 192 pt, then outward to 242 pt, pausing to capture each step.
2. Release. Narrow the window to 922 and then 900 points. Expand it to
   944 points again and verify the preferred width returns within one point.

The titlebar edge and the Files edge matched in all ten measured frames.
In the narrowest frame both were at 233 pt. After expanding the window
both were at 241 pt. The separate 2× renderer regression checks the width
sent to AppKit on every input frame. [Measurement trace](macos-26-live-resize/trace.json)

| Composed frame | Result |
| --- | --- |
| [Dragging inward](macos-26-live-resize/01-inward-drag.png) | Both edges are at 192 pt. |
| [Dragging outward](macos-26-live-resize/02-outward-drag.png) | Both edges are at 242 pt. |
| [Narrow window](macos-26-live-resize/03-narrowed-window.png) | At 900 points, both edges follow the temporary cap. |
| [Window restored](macos-26-live-resize/04-restored-window.png) | At 944 points, both edges return to the saved width within one point. |

### Files divider collapse threshold

The [native collapse replay](https://github.com/stokaro/arcforge/actions/runs/46999125115)
built ArcForge from `cc672d2eaa2afe0ab47b5bc22917bda93555f949` on macOS
26.7.2 (25G332), ARM64, at 1×. The
[probe checkout](https://github.com/stokaro/arcforge/tree/0c0159b93cb1333a5f1943770267328021a80ef4)
adds only capture code and its workflow to that application source.
The original 944 × 628 composed PNGs include the native toolbar and
window controls. The Light workspace starts without an archive and
with Files at 230 points, Inspector at 300, and 32 synthetic pinned
folders.

1. Hold the Files divider along the Files heading. Move inward through
   219 and 195 points to establish the normal drag. Continue to 125,
   then 86 points. The sidebar and titlebar hold at 160 points.
2. Move back to 185 points and then inward again to 86, without
   releasing. Both edges move together and return to 160 points.
3. Continue to 72 points, below the 80-point threshold. The pane closes
   before mouse-up. The Inspector divider stays in place. Release and
   use Command-B to reopen Files at 160 points.

| Observed state | Original frame |
| --- | --- |
| Files at its 160-point minimum with the button held | [At minimum](macos-files-collapse/04-minimum.png) |
| Files and titlebar edges back at 185 points during the same drag | [Reversed while held](macos-files-collapse/06-reversed-while-held.png) |
| Files closed after crossing the midpoint and before release | [Collapsed while held](macos-files-collapse/08-collapsed-while-held.png) |
| Files back at 160 points after Command-B | [Reopened](macos-files-collapse/10-reopened-from-view-shortcut.png) |

[Ten-stage measurement report](macos-files-collapse/sidebar.json) · [Full capture artifact](https://github.com/stokaro/arcforge/actions/runs/46999125115/artifacts/15668773532)

### Reversing a held drag on either divider

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47001871175)
built the ordinary application at `a8ba75d2f8f102eb6d25bbfc8cba97eafd675ea1`.
The [probe source](https://github.com/stokaro/arcforge/tree/a5b58a41d9662e0b5b0ab33c7a52d17762acb679)
adds the driver and workflow. The session ran macOS 26.7.2 (25G332)
ARM64 at 1×. The original 944 × 628 composed PNGs include the native
window chrome. The Light workspace starts without an archive and
with Files at 230 points, Inspector at 300, and 32 synthetic pinned
folders.

1. Grab the Files divider. Move to 219 and 195 points to verify the
   grab, then toward the edge to 125 points. The sidebar holds 160.
   Move to 72 points, below the 80-point threshold. The pane closes.
   With the same press still held, move back to 86 points and then
   195. The pane reopens at 160 and tracks the pointer to 195.
2. Repeat from the opposite edge. Inspector holds 280 points,
   collapses when the pointer reaches 130, and reopens when pulled
   back to 154. Continue to 298 and release.
3. The other pane's divider stays at the same coordinate during
   each gesture. The Files divider and titlebar boundary stay
   aligned in the captured states.

| State while the original press is held | Files | Inspector |
| --- | --- | --- |
| Collapsed beyond the midpoint | [Files](macos-reversible-dividers/files-05-collapsed-while-held.png) | [Inspector](macos-reversible-dividers/inspector-05-collapsed-while-held.png) |
| Reopened while moving back | [Files](macos-reversible-dividers/files-06-reopened-while-held.png) | [Inspector](macos-reversible-dividers/inspector-06-reopened-while-held.png) |

[Sixteen-stage measurement report](macos-reversible-dividers/sidebar.json)

### Restoring the width from the start of the drag

The [native run](https://github.com/stokaro/arcforge/actions/runs/47007896216)
built application source `b384e3dbd40f3497a82e8867377ae77120be2c25` using
`cargo build --locked --target aarch64-apple-darwin -p arcforge`.
It used the same synthetic fixture, window, and Light appearance as the held
drag replay. The 944 × 628 composed PNGs include the native window controls on
macOS 26.7.2 (25G332), ARM64, at 1×. The [probe checkout](https://github.com/stokaro/arcforge/tree/8e3a166)
adds only development capture code to that application source.

1. Resize Files to 195 pt and release. Start a second drag, collapse Files,
   reverse enough to reopen it, and collapse again while still holding.
2. Release while Files is closed and use View → Show Sidebar (Command-B).
   Files returns to 195 pt. Inspector stays at 300 pt throughout.
3. Repeat with Inspector at 298 pt. After releasing it closed, use View →
   Show Inspector (Command-I). Inspector returns to 298 pt and Files stays
   at 230 pt throughout this second sequence.

| Pane | Collapsed again while held | Reopened from View after release |
| --- | --- | --- |
| Files | [Closed](macos-pane-width-restoration/files-09-recollapsed.png) | [195 pt](macos-pane-width-restoration/files-10-menu-reopened.png) |
| Inspector | [Closed](macos-pane-width-restoration/inspector-09-recollapsed.png) | [298 pt](macos-pane-width-restoration/inspector-10-menu-reopened.png) |

[Measurements](macos-pane-width-restoration/sidebar.json) · [Raw artifact](https://github.com/stokaro/arcforge/actions/runs/47007896216/artifacts/15672867846)

The focused renderer regression covers settings persistence and compact
windows. The platform captures below test the earlier collapse behavior.

### First movement of a held divider

The [native comparison](https://github.com/stokaro/arcforge/actions/runs/47059129965)
built the ordinary application at `1ccfbdcc1070001b5b0176ed6a50b9e000c01b67`
and `e3d9d758c671f8b295771c01b5680e518e7973b9` with
`cargo build --locked --target aarch64-apple-darwin -p arcforge` on
the same macOS 26.7.2 (25G332) ARM64 runner. Both windows use the Light
appearance, native chrome, the 32 synthetic pinned folders, and the same
944 × 628 geometry at 1×. [Probe checkout](https://github.com/stokaro/arcforge/tree/ae3a820a06f056564b3c03f550ebac95ae85060a)

Press the primary button at each divider. While holding it, move one point
toward the window edge, then two points, and capture the window at each stop.
The old Files edge stays at x = 230 pt at both stops. The fixed edge follows
to 229 and 228 pt. The old Inspector edge stays at x = 645 pt. The fixed
edge follows to 646 and 647 pt. In both tests the opposite edge stays fixed.

| Pane after two points of held motion | Before | After |
| --- | --- | --- |
| Files | [230 pt](macos-divider-first-motion/baseline/files-03-small-drag.png) | [228 pt](macos-divider-first-motion/candidate/files-03-small-drag.png) |
| Inspector | [645 pt](macos-divider-first-motion/baseline/inspector-03-small-drag.png) | [647 pt](macos-divider-first-motion/candidate/inspector-03-small-drag.png) |

[Before measurements](macos-divider-first-motion/baseline/first-motion.json) · [After measurements](macos-divider-first-motion/candidate/first-motion.json) · [Raw artifact](https://github.com/stokaro/arcforge/actions/runs/47059129965/artifacts/15696696867)

The comparison verifies the first movements delivered in held-input frames.
A separate [application timing trace](https://github.com/stokaro/arcforge/actions/runs/47009089022)
identified the initial jump. Measuring steady drag motion requires input
with consistent event intervals and composed-frame timing.

### Continuous Files divider motion on macOS

The active Light windows ran on hosted macOS 26.7.2 (25G332) ARM64 at 1×.
Both runs start without an archive, with 32 synthetic pinned folders and Files
and Inspector widths of 230 and 300 points. The held drags stay above the
collapse threshold and leave the right divider alone.

The [WindowServer run](https://github.com/stokaro/arcforge/actions/runs/47156590602)
built `8684244a0ec2cf3b11d4a3cb1afc50f2896b6fd3` with
`cargo build --locked --target aarch64-apple-darwin -p arcforge`. The
[probe checkout](https://github.com/stokaro/arcforge/tree/86be4034caaaa34b870e78f09f62f28a3c4b6ee9)
adds a standalone driver. The production paths match the merge of [#418](https://github.com/stokaro/arcforge/pull/418).
The driver posts 240 Quartz moves in four passes through x = 174–244 points
and returns to x = 230 before release. It verifies the foreground owner and
captures one window ID. It uses complete ScreenCaptureKit frames and their
presentation timestamps. The tables use the nearest-rank 95th percentile.

| Composed trace | Median | 95th percentile | Maximum |
| --- | ---: | ---: | ---: |
| Time between pointer posts | 33.339 ms | 45.524 ms | 224.002 ms |
| Time between complete frames during posting | 16.564 ms | 25.896 ms | 182.271 ms |
| Files divider movement between those frames | 0 pt | 3 pt | 9 pt |
| Distance from the most recent pointer post to the presented Files edge | 3 pt | 8 pt | 12 pt |

The AppKit title-bar edge and the workspace divider share the same x coordinate
in all 422 complete frames during posting. Quartz posts arrived too irregularly
to qualify continuous motion at the requested 8.33 ms input interval. The
pointer offset combines input delivery, application work, and presentation.
[Unaltered composed trace](macos-continuous-divider/windowserver-motion.json)

The [paired run](https://github.com/stokaro/arcforge/actions/runs/47158140734)
uses the same 240-position input sequence, capture code, and hosted session
for ArcForge and an [AppKit split-view fixture](https://github.com/stokaro/arcforge/blob/80a0fbc118d808732b12f073f4ff2d7a550798cc/scripts/macos_native_split_view_fixture.swift).
The fixture has three flat panes. Both captures run at 1× on the same display,
which reports 60 Hz. Each value below gives the median, 95th percentile, and
maximum in that order.

| Paired trace | ArcForge | AppKit fixture |
| --- | ---: | ---: |
| Time between pointer posts (ms) | 30.614 / 45.329 / 184.532 | 34.153 / 41.531 / 58.923 |
| Time between complete frames during posting (ms) | 19.597 / 103.230 / 242.858 | 16.714 / 21.085 / 26.296 |
| Files divider movement between those frames (pt) | 0 / 4 / 8 | 1 / 1 / 2 |
| Distance from the most recent pointer post to the presented edge (pt) | 5 / 10 / 14 | 1 / 2 / 3 |

ArcForge had 53 gaps longer than two 60 Hz refresh intervals among 235 sample
intervals. The AppKit fixture had zero among 430. ArcForge's title-bar and Files
edges agreed in all 236 complete frames during posting. Input delivery and
capture timing varied between runs. The traces record larger divider steps in the hosted ArcForge window. The
AppKit fixture has no workspace content, so attribution requires a controlled
comparison within ArcForge.
[ArcForge trace](macos-continuous-divider/paired-arcforge-motion.json) ·
[AppKit trace](macos-continuous-divider/paired-appkit-motion.json) ·
[Raw paired artifact](https://github.com/stokaro/arcforge/actions/runs/47158140734/artifacts/15752466366)

The separate [frame-stage run](https://github.com/stokaro/arcforge/actions/runs/47157003919)
built [diagnostic checkout `6f8c6d6`](https://github.com/stokaro/arcforge/tree/6f8c6d64480b1b79a4e0cff6e30f62f455032859)
from the same production revision. It uses the same workspace at 944 × 628
pixels with native chrome. It posts 221 moves and ends with Files at 211
points. The two screenshots capture the settled endpoints. The 119 input-bearing
frames agree with egui's current pointer position to the reported precision.
Table values are measured intervals on the UI thread, including any scheduling
interruptions during the measured stage.

| UI-thread stage | Median | 95th percentile | Maximum |
| --- | ---: | ---: | ---: |
| Prepare frame | 0.264 ms | 0.906 ms | 2.998 ms |
| Lay out workspace | 5.300 ms | 11.697 ms | 195.889 ms |
| Service native picker and update AppKit shell | 6.200 ms | 14.277 ms | 66.670 ms |
| Sum of the three stages per frame | 12.116 ms | 22.970 ms | 203.202 ms |

The longest measured frame spent 195.889 ms in workspace layout and 7.015 ms
in the native stage. Another frame took 114.603 ms in layout and 66.670 ms in
the native stage. These measurements leave the cause of the outliers and the
reported motion on a physical display open.

[Start at 230 points](macos-continuous-divider/01-files-at-230-points.png) ·
[End at 211 points](macos-continuous-divider/02-files-at-211-points.png) ·
[Pointer posts](macos-continuous-divider/instrumented-pointer-posts.csv) ·
[Frame stages](macos-continuous-divider/instrumented-frame-stages.csv) ·
[Build metadata](macos-continuous-divider/instrumented-build.json)

#### Files pane with and without pinned folders

A [second frame-stage run](https://github.com/stokaro/arcforge/actions/runs/47159639290)
uses the same instrumented binary and desktop for four 221-move drags.
Each launch has its own settings. The run alternates the order at the midpoint
so both a first and a last capture show the populated pane. Native captures
show the [32 pinned folders](macos-continuous-divider/files-workload/01-pinned/before.png)
and [default Files pane](macos-continuous-divider/files-workload/02-default/before.png)
before the gesture. The frame-stage measurements use input-bearing frames.

| Launch | Files contents | Median pointer post gap | Median workspace layout | Median measured frame stages | Frame stages p95 |
| --- | --- | ---: | ---: | ---: | ---: |
| [1](macos-continuous-divider/files-workload/01-pinned/timing.csv) | 32 synthetic pins | 33.096 ms | 6.769 ms | 14.850 ms | 33.124 ms |
| [2](macos-continuous-divider/files-workload/02-default/timing.csv) | Default locations | 32.146 ms | 2.713 ms | 7.332 ms | 13.633 ms |
| [3](macos-continuous-divider/files-workload/03-default/timing.csv) | Default locations | 30.141 ms | 3.233 ms | 9.077 ms | 13.606 ms |
| [4](macos-continuous-divider/files-workload/04-pinned/timing.csv) | 32 synthetic pins | 28.241 ms | 6.376 ms | 14.249 ms | 22.344 ms |

Both launches with pinned folders took longer in the measured frame stages,
even though the last pinned launch sent pointer events fastest by the median.
The median call that constructs and posts a Quartz move ranged from 0.051 to
0.142 ms. The median time between the scheduled deadline and the start of that
call ranged from 19.688 to 24.759 ms. Pointer delivery and frame work therefore
need separate measurements. The table motivates profiling Files row layout in
the populated workspace. The cost of individual Files row operations is still unmeasured.
[Probe source](https://github.com/stokaro/arcforge/tree/3ccf83f49da234cfdccc1489ee66af9c51de2a5c) ·
[Raw artifact](https://github.com/stokaro/arcforge/actions/runs/47159639290/artifacts/15752407794)


#### Cost of Files row measurement and drawing

A [row profile](https://github.com/stokaro/arcforge/actions/runs/47161115409)
repeated the same four-run sequence. Instrumentation separates the width
measurement pass from the rest of the virtualized row loop. The tooltip text
column measures formatting inside that loop. AppKit time includes the native
picker service and shell updates. All values are medians of input-bearing
frames in the 1× macOS 26.7.2 debug builds.

| Launch | Rendered rows | Width pass | Row loop | Tooltip text within row loop | Workspace | Native stage |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [1. Pinned](macos-continuous-divider/files-row-profile/01-pinned/timing.csv) | 21 | 0.105 ms | 1.867 ms | 0.121 ms | 9.494 ms | 12.107 ms |
| [2. Default](macos-continuous-divider/files-row-profile/02-default/timing.csv) | 4 | 0.051 ms | 0.256 ms | 0.018 ms | 5.827 ms | 7.459 ms |
| [3. Default](macos-continuous-divider/files-row-profile/03-default/timing.csv) | 4 | 0.031 ms | 0.163 ms | 0.014 ms | 4.008 ms | 5.825 ms |
| [4. Pinned](macos-continuous-divider/files-row-profile/04-pinned/timing.csv) | 21 | 0.071 ms | 0.809 ms | 0.072 ms | 4.900 ms | 6.251 ms |

Width measurement used less than 0.11 ms at the median in each run. Its 95th
percentile was 1.370 ms in the first pinned launch and 0.330 ms in the last.
The row loop and the native stage took more time. The renderer and native
stage also vary between launches with the same contents. The timing supports
profiling those stages before introducing a persistent width cache.
[Probe source](https://github.com/stokaro/arcforge/tree/b03530437a4a216002b37232c372be5af8e3ca62) ·
[Raw artifact](https://github.com/stokaro/arcforge/actions/runs/47161115409/artifacts/15753504421)

#### Skipping unchanged AppKit control values

The [debug](https://github.com/stokaro/arcforge/actions/runs/47163595789) and
[release](https://github.com/stokaro/arcforge/actions/runs/47162961429) runs compare
four launches each, in baseline, changed-only, changed-only, baseline order.
The changed-only variant compares current values before writing toolbar and
menu properties and the window's edited state. Both variants keep the original
AppKit divider geometry calls and use the same 32-pinned-folder fixture.
The release run uses `cargo build --release --locked --target aarch64-apple-darwin -p arcforge`.
The debug run uses the same command with the default Cargo profile. Both use a
1× macOS 26.7.2 ARM64 hosted session. The table shows release medians for the
AppKit stages and the 95th percentile of the composed sample intervals.

| Launch | Title bar and toolbar | Pane geometry and layout | Menu | Composed sample interval, p95 |
| --- | ---: | ---: | ---: | ---: |
| [1. Baseline](macos-continuous-divider/appkit-control-writes/release/01-baseline/timing.csv) | 0.044 ms | 2.933 ms | 0.013 ms | 27.731 ms |
| [2. Changed-only](macos-continuous-divider/appkit-control-writes/release/02-changed-only/timing.csv) | 0.052 ms | 4.508 ms | 0.019 ms | 45.698 ms |
| [3. Changed-only](macos-continuous-divider/appkit-control-writes/release/03-changed-only/timing.csv) | 0.039 ms | 2.323 ms | 0.016 ms | 20.737 ms |
| [4. Baseline](macos-continuous-divider/appkit-control-writes/release/04-baseline/timing.csv) | 0.039 ms | 2.250 ms | 0.012 ms | 40.136 ms |

Pane geometry and layout take most of the time inside `NativeShell::update`.
Skipping unchanged control values did not give a repeatable reduction in
release sample intervals. Debug-only timing is more variable. The two
changed-only runs took 7.343 and 6.837 ms at the median in the overall native
stage. The baselines took 8.651 and 6.969 ms at the median.

The release compositor recorded 302–410 complete frames per input sequence.
The divider detector found the body edge in only 158–240 frames, so these
captures cannot establish the size of the divider steps. The unaltered
[release baseline after release](macos-continuous-divider/appkit-control-writes/release/01-baseline/after.png)
is legible. [Release changed-only before the drag](macos-continuous-divider/appkit-control-writes/release/02-changed-only/before.png),
[release changed-only after the drag](macos-continuous-divider/appkit-control-writes/release/02-changed-only/after.png),
and [debug baseline after the drag](macos-continuous-divider/appkit-control-writes/debug-build/04-baseline/after.png)
show horizontal rendering artifacts in the workspace while AppKit's buttons
remain legible. The screenshots establish a capture problem across variants.
The exact `main` CI run has legible composed startup and pane-toggle scenes at
1280 × 800. Those scenes use the normal capture fixture and do not replay this
held divider gesture. The source of the artifacts still needs verification.
[Independent `main` captures](https://github.com/stokaro/arcforge/actions/runs/47157320129/artifacts/15752821053)

[Raw debug comparison](https://github.com/stokaro/arcforge/actions/runs/47163595789/artifacts/15754332743) ·
[Raw release comparison](https://github.com/stokaro/arcforge/actions/runs/47162961429/artifacts/15755191176)

## Reverse the same held drag on desktop dividers

The original GNOME 125% build received a reverse pointer movement from
119.8 to 193.8 logical points while the primary button was still down.
Files stayed collapsed. The portable workspace lost the divider's drag
state when it removed the pane. [Baseline frame and Wayland trace](https://github.com/stokaro/arcforge/blob/0b2e8aaf13b5a76e882f1b2c8639a3f5086ab961/screenshots/sidebar-resize/README.md#gnome-shell-wayland-at-125)

The fixed application source is
`ab1c409381f5be56358c3975bd58071e4318b1c9`. On Ubuntu 24.04 ARM64,
GNOME Shell 46.0 and Mutter 46.2, build with
`CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`.
Use an empty light workspace and a 1440 × 900 dummy Wayland output at
125% in Xvfb. The observed client is 900 × 450 logical points, with a
1125 × 563 buffer. The original captures show the composed 1600 × 1000
desktop with both pane controls visible.

1. At y = 328 in the outer display, grip Files at x = 435. Move through
   x = 405, 441, and 403, then x = 335. Keep the primary button down and
   pull back to x = 409. Collapse again at x = 335 before releasing.
2. Click Files in the toolbar at (272, 175); the divider returns to the
   218-pixel starting measurement. Repeat with Inspector from x = 785.
   The outward reversal at x = 794 reopens it after collapsing at
   x = 890. Collapse again at x = 890 and release.
3. Click Inspector at (1059, 175). Its original width of 330 pixels
   returns. The opposite divider stays fixed on every stop.

| Scene | Files | Inspector |
| --- | --- | --- |
| Collapsed with the primary button held | [Collapsed](gnome-reversible-dividers/03-files-collapsed-while-held.png) | [Collapsed](gnome-reversible-dividers/06-inspector-collapsed-while-held.png) |
| Reopened while the same press is held | [192 px](gnome-reversible-dividers/04-files-reversed-while-held.png) | [321 px](gnome-reversible-dividers/07-inspector-reversed-while-held.png) |
| Both widths restored from the toolbar | [218 px](gnome-reversible-dividers/08-both-reopened.png) | [330 px](gnome-reversible-dividers/08-both-reopened.png) |

[17-stage report](gnome-reversible-dividers/divider-report.json) ·
[Wayland protocol excerpt](gnome-reversible-dividers/protocol-excerpt.txt) ·
[Build identity](gnome-reversible-dividers/build.txt) ·
[Desktop package versions](gnome-reversible-dividers/versions.txt)

The workspace regression also covers loss of focus, a show command issued
while the button is still held, and the original width after a second
collapse. The Wayland replay uses the primary pointer and checks the held
button in every captured drag state.

The [native Windows and macOS replay](https://github.com/stokaro/arcforge/actions/runs/47153312701)
used the same application source and an empty light workspace. Windows
Server 2025 x64 build 26100 ran at 96 DPI, with a 946 × 622 composed
window. The driver used Win32 pointer input, compared the composed
divider pixels, and located the toolbar toggles through UI Automation.
Files started at 220 px and Inspector at 330 px. Each closed, reopened
with the same press still held, then closed again. After release,
the toolbar restored both original widths.

On macOS 26.7.2 (25G332) ARM64, Quartz input drove the existing
half-minimum threshold in a 944 × 628 composed AppKit window at 1×.
Files and Inspector reopened during the held movement and remained open
after release. The Files titlebar and body edges stayed aligned.

| Scene | Windows | macOS |
| --- | --- | --- |
| Files reopened while held | [194 px](windows-reversible-dividers/04-files-reversed-while-held.png) | [Minimum width](macos-reversible-dividers-current/files-06-reopened-while-held.png) |
| Inspector reopened while held | [318 px](windows-reversible-dividers/05-inspector-reversed-while-held.png) | [Minimum width](macos-reversible-dividers-current/inspector-06-reopened-while-held.png) |
| Measurements | [Win32 replay](windows-reversible-dividers/divider.json) | [Quartz replay](macos-reversible-dividers-current/sidebar.json) |

[Windows restored widths](windows-reversible-dividers/06-restored.png) ·
[Windows build source](windows-reversible-dividers/application-source.txt) ·
[Windows raw captures](https://github.com/stokaro/arcforge/actions/runs/47153312701/artifacts/15749948912) ·
[macOS raw captures](https://github.com/stokaro/arcforge/actions/runs/47153312701/artifacts/15750191849)

### AppKit divider geometry during drag and window resize

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47167550385)
built `608f608a2a6bcad8bbb90b91810d854b499d3236` with
`cargo build --locked --target aarch64-apple-darwin -p arcforge` and drove it
with Quartz events from [probe `59f034a`](https://github.com/stokaro/arcforge/tree/59f034a71227cb8effc2e9cdbc3a3bea0a8f7737).
The macOS 26.7.2 (25G332) ARM64 session used a 944 × 628 composed window,
Light appearance, backing scale 1×, no archive and 32 synthetic pinned folders.
Files and Inspector start at 230 and 300 points. The captions and content are
from the same window.

1. Drag Files through 219 and 195 pt, hold it at its 160 pt minimum, cross
   the 80 pt collapse threshold, and pull back to reopen while still held.
   Set Files at 195 pt and release. Repeat for Inspector through 291 and
   285 pt, holding its 280 pt minimum and crossing its 140 pt threshold.
   Set Inspector at 298 pt and release.
2. Narrow the window to 900 pt through the native window size and restore it
   to 944 pt. Inspect both dividers after each size change. Files stays at
   x = 195 pt in the title bar and workspace. Inspector moves from x = 647
   to x = 603 and returns to x = 647.

The 18 measurements confirm both sides resize, collapse and reopen during
one held gesture, with the opposite edge fixed during each pane drag.
[Files reopened](macos-divider-geometry/files-06-reopened-while-held.png) ·
[Inspector reopened](macos-divider-geometry/inspector-06-reopened-while-held.png) ·
[Narrowed window](macos-divider-geometry/window-narrowed.png) ·
[Restored window](macos-divider-geometry/window-restored.png) ·
[All transitions](macos-divider-geometry/sidebar.json)

A separate [four-launch release probe](https://github.com/stokaro/arcforge/actions/runs/47166885961)
compared the same geometry rule in baseline, candidate, candidate, baseline
order. The baseline wrote two positions in all 282 frames with pointer moves.
The candidate wrote one position in 314 of 317 frames with pointer moves and
zero in the remaining three. Median pane sync was 2.724–4.313 ms in baseline
launches and 2.394–2.604 ms in candidate launches. The corresponding 95th
percentiles were 6.660–10.056 ms and 5.431–5.618 ms. One baseline composed
trace failed its capture precondition. Edge detection was incomplete in the
other three traces. Continuous presentation and a physical Retina display
still need verification. [Raw release measurements](https://github.com/stokaro/arcforge/actions/runs/47166885961/artifacts/15756721900)

### Held reversal on Plasma Wayland at 125%

The [Linux ARM64 bundle](https://github.com/stokaro/arcforge/actions/runs/47157320129/artifacts/15752806968)
from [main at e473964](https://github.com/stokaro/arcforge/commit/e47396401fe1ed3100358c109eabf75f3e92dd7d)
ran on Debian 13.8 ARM64 with Plasma 6.3.6 and Breeze light.
Use the [Plasma fractional setup](#plasma-wayland-at-125), with KWin Wayland
in Weston 14.0.2 and a fresh 900 × 600 logical-point workspace with no
archive open. Verify the negotiated scale of 150/120 and the 1125 × 750
client buffer. The original 1600 × 1000 desktop frames include the Plasma
window decorations. The nested compositor displays the ArcForge client at
about half the width of its buffer, so calibrate input separately from the
composed image. The Plasma wallpaper finishes loading between the Files
and Inspector captures.

1. Calibrate with the outer pointer at (220, 240) and (390, 300). The
   client receives (219.2, 180) and (389.2, 240) logical points.
2. At outer y = 260, grab Files at x = 221. Drag to 191, collapse at
   121, pull back to 195, and collapse again at 121 before releasing.
   Click the Files toggle at (44, 105).
3. At the same height, grab Inspector at x = 571. Drag to 597,
   collapse at 676, pull back to 580, and collapse again at 676
   before releasing. Click the Inspector toggle at (839, 105).

| State | Files | Inspector |
| --- | --- | --- |
| Collapsed with the primary button held | [0 px](plasma-reversible-dividers/02-files-collapsed.png) | [0 px](plasma-reversible-dividers/05-inspector-collapsed.png) |
| Reopened while the same press is held | [121 px](plasma-reversible-dividers/03-files-reopened-while-held.png) | [201 px](plasma-reversible-dividers/06-inspector-reopened-while-held.png) |
| Start widths restored from the toolbar | [137 px](plasma-reversible-dividers/07-inspector-restored.png) | [206 px](plasma-reversible-dividers/07-inspector-restored.png) |

Widths in the table are outer screenshot pixels. The opposite divider
stayed fixed at each measured stop. Wayland reports one primary press and
one release per drag. Where two pointer objects report the same serial,
the replay counts it as a single event. The window title, menus, toolbar
toggles, empty drop target, and inspector keep their layout throughout.
The captures cover the empty light workspace. Physical display sharpness
and continuous frame pacing remain unverified.

[Thirteen-stage report](plasma-reversible-dividers/divider-report.json) ·
[Wayland protocol excerpt](plasma-reversible-dividers/protocol-excerpt.txt) ·
[Desktop package versions](plasma-reversible-dividers/versions.txt)

## Windows Server 2025 x64 and Linux X11 x64

The [native probe](https://github.com/stokaro/arcforge/actions/runs/46883832720) verified and unpacked the two [development bundles](https://github.com/stokaro/arcforge/actions/runs/46882126204) from PR #348. The package source `d8eb729f3291501d6bd5c6daa6a2c08b74143bcd` has the same tree `7a294ceb1856e14b308ead5858c6dd06c2d1d02c` as `c3c6d1a`. The [standalone probe checkout](https://github.com/stokaro/arcforge/tree/b9b139d1609a2a9f0556a3d37d4f8ccb72b758e0) records the source used to operate those packages.

- **Windows Server 2025 x64, build 26100 at 96 DPI.** The 946 × 622 composed frames include the Windows caption. The driver uses Win32 `SendInput`, reads the rendered dividers, and locates the reopening buttons through Windows UI Automation. [Measurements](windows-x64/divider.json) · [Package identity](windows-x64/provenance.json) · [Raw artifact](https://github.com/stokaro/arcforge/actions/runs/46883832720/artifacts/15603948989)
- **Ubuntu 24.04 x64 with Openbox on X11.** The 1600 × 1000 Xvfb desktop at 1× contains the 944 × 590 client and its native window frame. The driver uses X11 XTEST on an isolated display and verifies the held button and pointer coordinates. The home directory contains only synthetic examples. [Measurements](linux-x11-x64/divider.json) · [Package identity](linux-x11-x64/provenance.json) · [Raw artifact](https://github.com/stokaro/arcforge/actions/runs/46883832720/artifacts/15604172244)

In both sessions start with fresh light settings, no archive, Files at 220 pt and Inspector at 330 pt. Drag Files inward to 190 pt and observe that it stays open. Move the same held pointer to 120 pt from the left edge and verify that Files closes. Release and reopen it from the toolbar at 160 pt. Repeat from the opposite edge for Inspector, going through 305 pt and 225 pt, then reopen it at 280 pt. Both runs keep the opposite divider fixed. The sampled Linux hairlines land one pixel inside the corresponding pane edges.

The empty-archive drop outline independently confirms the larger central viewport in the composed frames. Its horizontal center moves from 418 to 308 px when Files closes on Windows and from 417 to 307 px on X11. With Files reopened and Inspector closed it lies at 553 and 552 px, respectively. All figures are relative to the application frame or X11 client.

| State | Windows composed frame | X11 desktop frame |
| --- | --- | --- |
| Both panes open | [Windows](windows-x64/01-open.png) · `a51f776d976087348a1ad0c52d3f62c545fe5bf09b097e20afaca3bf3be05b19` | [X11](linux-x11-x64/01-open.png) · `ac0fc88c8ed60b791126fda580d11a8e54f7d22bcbca4caf800e84f109e23d4e` |
| Files closed before mouse-up | [Windows](windows-x64/02-files-closed-while-held.png) · `6e980b3118d87c423a0158969a5ce25c4268aaa1e1bfcbd04fd6213c8706f121` | [X11](linux-x11-x64/02-files-closed-while-held.png) · `22c32038c128a4b32d6350cd85bcca2e9a703495ebd3b9e70b765097e9448950` |
| Inspector closed before mouse-up | [Windows](windows-x64/03-inspector-closed-while-held.png) · `f1de72dc6854d61b2a54ee59e05a042f354bc2dc67adab77e20bd5af3053734a` | [X11](linux-x11-x64/03-inspector-closed-while-held.png) · `8755a130a8af258e1ad2db79b4f5b25f1d2859cebaa56a5151623c48602a7f81` |

## GNOME Shell and Plasma Wayland

Both sessions used the checksum-verified Linux ARM64 development package
from main `69425a813042f6b0bd773d6d9a3976d834f125cf`. ArcForge started
without an open archive in the Light appearance. The Files pane showed an
isolated home with two synthetic folders. Each session was replayed in
1100 × 680 and 900 × 680 clients at 1×. The unchanged capture files are
1600 × 1000 pixels with compositor output and window chrome.
[CI artifact](https://github.com/stokaro/arcforge/actions/runs/46994296133/artifacts/15667158431) · [Package identity](linux-wayland/package.json)

- **GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04 ARM64.** A nested Shell ran as the GNOME Session Manager display-server component, with a 1440 × 900 logical output in Xvfb at 96 DPI. GNOME Settings reported animations disabled. [Wayland size, scale and button events](linux-wayland/gnome/protocol-excerpt.txt)
- **Plasma 6.3.6 and KWin 6.3.6 on Debian 13.8 ARM64.** KWin used QPainter on a 1440 × 900 logical output inside Weston 14.0.2 with Pixman. The Breeze test profile set the KDE animation factor to zero. [Wayland size, scale and button events](linux-wayland/plasma/protocol-excerpt.txt)

For a replay, use empty portable settings with Files at 220 points and
Inspector at 330 points. Start the app in the inner Wayland session with
`DISPLAY` unset. Use XTEST pointer events on the outer Xvfb display and
allow motion to arrive at the compositor before each press or release.

1. Grab the Files divider. Move to 190, then 242, then 188 points from the
   left edge without releasing. In the 900-point client, use 226 points
   for the outward stop. Capture the moving divider and confirm the right
   divider stays fixed.
2. Keep holding at 120 points from the left edge. Files disappears while
   the primary button is down. Release and reopen Files from the toolbar.
3. Grab the Inspector divider and keep holding through 304, 355, then
   310 points from the right edge. Move to 225 points to collapse it.
   Release and reopen Inspector with its toolbar button.
4. Measure the rendered hairlines at three vertical positions and check
   the button mask before every held capture. Verify the opposite pane's
   position during each move, collapse, release, and reopen.

The same measured positions were observed in both sessions. Files
followed all three pointer stops and reopened at 160 points, measured
159 pixels to its inside hairline. Inspector followed its three stops
and reopened at 280 points. Each collapsed pane stayed closed after
release, and the opposite pane held its position.

| State | GNOME Shell | Plasma |
| --- | --- | --- |
| Files at the outward drag stop in the 1100-point client | [Frame](linux-wayland/gnome/01-files-resizing-1100.png) | [Frame](linux-wayland/plasma/01-files-resizing-1100.png) |
| Files collapsed while held in the 1100-point client | [Frame](linux-wayland/gnome/02-files-collapsed-1100.png) | [Frame](linux-wayland/plasma/02-files-collapsed-1100.png) |
| Inspector collapsed while held in the 900-point client | [Frame](linux-wayland/gnome/03-inspector-collapsed-900.png) | [Frame](linux-wayland/plasma/03-inspector-collapsed-900.png) |
| Both panes reopened in the 900-point client | [Frame](linux-wayland/gnome/04-panes-reopened-900.png) | [Frame](linux-wayland/plasma/04-panes-reopened-900.png) |
| Measurements | [1100 points](linux-wayland/gnome/divider-1100.json) · [900 points](linux-wayland/gnome/divider-900.json) | [1100 points](linux-wayland/plasma/divider-1100.json) · [900 points](linux-wayland/plasma/divider-900.json) |

The [Windows 11 ARM64 replay](#windows-11-arm64) below covers both held
gestures. Windows 11 x64 and continuous divider frame pacing still need
live verification.

### GNOME Shell Wayland at 125%

The [Linux ARM64 release bundle](https://github.com/stokaro/arcforge/actions/runs/47132577992/artifacts/15738311545)
from `e80b564f785adeda7e6120399c84976aa1360a75` ran on Ubuntu 24.04 ARM64
with GNOME Shell 46.0 and Mutter 46.2. The light workspace starts without an
archive, with two synthetic locations, Files at 220 pt and Inspector at
330 pt. The originals are 1600 × 1000 Xvfb desktop captures.

1. Enable Mutter's `scale-monitor-framebuffer` feature in the isolated
   session and start GNOME Shell with the dummy 1440 × 900 output. Apply
   scale 1.25 through `org.gnome.Mutter.DisplayConfig` and confirm the
   active logical monitor reports 1.25. Disable animations through GNOME
   Settings for this resize replay.
2. Launch ArcForge as a Wayland client. Verify the app receives scale
   150/120. The window settles at 900 × 450 logical points, with a
   1125 × 563 buffer. Mutter displays the client at approximately one
   outer screenshot pixel per logical point.
3. Use XTEST on the outer display. At y = 328, grab Files at x = 435 and
   move to 405, 441, 403, then 335 before releasing. Click Files at
   (272, 175). Grab Inspector at x = 785 and move to 811, 760, 805,
   then 890 before releasing. Click Inspector at (1059, 175).

| State | Files | Inspector |
| --- | --- | --- |
| Outward drag stop | [224 px](linux-wayland/gnome-fractional/02-files-resized-while-held.png) | [355 px](linux-wayland/gnome-fractional/04-inspector-resized-while-held.png) |
| Collapsed before mouse-up | [0 px](linux-wayland/gnome-fractional/03-files-collapsed-while-held.png) | [0 px](linux-wayland/gnome-fractional/05-inspector-collapsed-while-held.png) |
| Both reopened at original widths | [218 px](linux-wayland/gnome-fractional/06-both-reopened.png) | [330 px](linux-wayland/gnome-fractional/06-both-reopened.png) |

The opposite divider stays fixed on every stop. Measurements are in
outer screenshot pixels. A separate run pulled the held Files divider
back from x = 335 to x = 409 before release. Wayland delivered that
motion to the ArcForge client, but [Files stayed collapsed](linux-wayland/gnome-fractional/07-files-stays-collapsed-on-reversal.png).
That establishes a held-reversal gap in the tested revision. The successful
mouse-up and toolbar replay covers a separate interaction.

[Initial frame](linux-wayland/gnome-fractional/01-open.png) ·
[Measurements](linux-wayland/gnome-fractional/divider-report.json) ·
[Wayland protocol excerpt](linux-wayland/gnome-fractional/protocol-excerpt.txt) ·
[Reversal protocol](linux-wayland/gnome-fractional/reversal-protocol-excerpt.txt) ·
[Monitor state](linux-wayland/gnome-fractional/monitor-active.json) ·
[Bundle manifest](linux-wayland/gnome-fractional/application-build-info.json) ·
[Desktop package versions](linux-wayland/gnome-fractional/versions.txt)

### Plasma Wayland at 125%

The [Linux ARM64 release bundle](https://github.com/stokaro/arcforge/actions/runs/47132577992/artifacts/15738311545)
from `e80b564f785adeda7e6120399c84976aa1360a75` ran on Debian 13.8
ARM64, Plasma Shell 6.3.6 and Breeze 6.3.5 in light appearance. KWin's
QPainter output ran inside Weston 14.0.2 with Pixman. Xvfb captured the
composed 1600 × 1000 desktop including both compositors. The same
empty workspace starts with Files at 220 pt and Inspector at 330 pt.

1. Start the KWin Wayland backend with a 2300 × 1200 output and use the
   top-left window placement (`Windows/Placement=ZeroCornered` in
   `kwinrc`). Set its output to 1.25 with
   `kscreen-doctor output.WL-0.scale.1.25` before launching ArcForge.
2. Verify the app receives fractional scale 150/120. The Wayland client
   is 900 × 600 logical points and attaches a 1125 × 750 buffer.
3. Calibrate XTEST input with two `wl_pointer` positions before grabbing
   a divider. The outer positions (220, 240) and (390, 300) map to
   (219.2, 180) and (389.2, 240) in the client. The displayed app is half
   the size of its buffer in the outer capture. Sending input at the
   displayed divider coordinates missed the drag handle in the earlier run.
4. At y = 260 in the outer display, grab Files at x = 221 and move
   through 191, 227, 189, and 121. Release and click Files at (44, 105).
   Grab Inspector at x = 571 and move through 597, 546, 591, and 676.
   Release and click Inspector at (839, 105). Verify the outer primary
   button mask and read each hairline at three heights after each stop.

| State | Files | Inspector |
| --- | --- | --- |
| Outward drag stop | [140 px](linux-wayland/plasma-fractional/02-files-resized-while-held.png) | [222 px](linux-wayland/plasma-fractional/04-inspector-resized-while-held.png) |
| Collapsed before mouse-up | [0 px](linux-wayland/plasma-fractional/03-files-collapsed-while-held.png) | [0 px](linux-wayland/plasma-fractional/05-inspector-collapsed-while-held.png) |
| Both reopened at original widths | [136 px](linux-wayland/plasma-fractional/06-both-reopened.png) | [206 px](linux-wayland/plasma-fractional/06-both-reopened.png) |

Measurements are in outer screenshot pixels. The opposite divider stayed
fixed throughout each gesture. Both panes stayed collapsed after release
and returned to their starting widths when reopened. These frames cover
resize, collapse and width restoration in the light startup workspace.
The nested capture does not establish text sharpness on a physical
display or the frame pacing of continuous drag.

[Initial frame](linux-wayland/plasma-fractional/01-open.png) ·
[Measurements](linux-wayland/plasma-fractional/divider-report.json) ·
[Wayland protocol excerpt](linux-wayland/plasma-fractional/protocol-excerpt.txt) ·
[Bundle manifest](linux-wayland/plasma-fractional/application-build-info.json) ·
[Desktop package versions](linux-wayland/plasma-fractional/versions.txt)

### Windows 11 ARM64

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47197445267)
used the checksum-verified [development bundle](https://github.com/stokaro/arcforge/actions/runs/47187818424/artifacts/15767856889)
from clean main `5a3b6b365af8184ee7182e9a671bf16663bcc7b6` (tree
`5d5971afb17c86c3b9f1786945fd79561e308e96`). The ZIP package SHA-256 is
`014956a4fe3234bd0ad0516797217ab864f42916778dafc2f118abd022a1f5c8`.
The [probe source](https://github.com/stokaro/arcforge/tree/d921d530d57b04c4727615307dba7774a29eda60)
drove Windows 11 build 26200 at 96 DPI, with light appearance and a 946 × 622
composed window. ArcForge used Glow with the pinned software OpenGL driver,
an empty workspace, and synthetic settings with 220 px and 330 px panes.

Win32 input held the primary button through an inward resize, collapse,
outward reversal, and a second collapse on each pane. Both stayed closed
after release. The native pointer then clicked the toolbar toggles at bounds
reported by UI Automation. The opposite divider stayed fixed throughout.

| Measured stage | Files | Inspector |
| --- | ---: | ---: |
| Inward resize while held | 189 px | 304 px |
| Collapsed while held | 0 px | 0 px |
| Reversed while still held | [194 px](windows-arm64-reversible-dividers/04-files-reversed-while-held.png) | [318 px](windows-arm64-reversible-dividers/05-inspector-reversed-while-held.png) |
| Released after a second collapse | 0 px | 0 px |
| Reopened from the toolbar | 220 px | 330 px |

The [restored frame](windows-arm64-reversible-dividers/06-restored.png) shows
the caption controls, both toolbar buttons and the empty Inspector text.
The menu labels, primary actions and sidebar footer remain readable in all
three frames. The original input desktop was restored after the replay.

[13-stage measurements](windows-arm64-reversible-dividers/divider.json) ·
[Bundle manifest](windows-arm64-reversible-dividers/application-build-info.json) ·
[Full artifact](https://github.com/stokaro/arcforge/actions/runs/47197445267/artifacts/15769728323)

### Windows 11 ARM64 at 125 percent

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47623773668/job/146000495878)
used the checksum-verified [development bundle](https://github.com/stokaro/arcforge/actions/runs/47620050121/artifacts/15975298528)
from clean main `1e46f9365e5c6dc2dfc2ca9669affb5ee3812f13`. The
[probe source](https://github.com/stokaro/arcforge/tree/21ed87b70feb96f1040828ccd77676ba11292207)
exercised Windows 11 build 26200. Windows Display Settings selected
125 percent, and the ArcForge window measured 120 DPI in both appearances.
The original 1182 × 739 pixel frames include the Windows caption buttons
and window borders. ArcForge ran on a temporary Win32 input desktop using
Glow and the pinned software OpenGL driver.

1. Launch the packaged app without an archive and with separate portable
   preferences per appearance. Start with both panes open.
2. Drag the Files divider inward, cross the collapse threshold, and reverse
   direction before releasing. Confirm the pane reopens while the button
   remains down. Collapse it again and release. Repeat for Inspector.
3. After each release, click the pane's toolbar toggle and compare the width
   with the initial frame. The opposite divider must stay still throughout.

Both appearances produced the same measurements. The observer checked the
primary button state and pointer coordinates during the held stages. All 13
stages per appearance kept the opposite divider fixed. In the reviewed
frames the caption and toolbar stay readable, the workspace uses the freed
width, and the restored panes retain the complete Files footer and empty
Inspector message.

| Measured stage | Files | Inspector |
| --- | ---: | ---: |
| Inward resize while held | 237 px | 380 px |
| Collapsed before release | 0 px | 0 px |
| Reversed while still held | 243 px | 398 px |
| Released after a second collapse | 0 px | 0 px |
| Reopened from the toolbar | 275 px | 412 px |

| Native frame | Light | Dark |
| --- | --- | --- |
| Both panes initially open | [Open](windows-arm64-125-reversible-dividers/light/01-open.png) | [Open](windows-arm64-125-reversible-dividers/dark/01-open.png) |
| Files collapsed while held | [Closed](windows-arm64-125-reversible-dividers/light/02-files-closed-while-held.png) | [Closed](windows-arm64-125-reversible-dividers/dark/02-files-closed-while-held.png) |
| Inspector collapsed while held | [Closed](windows-arm64-125-reversible-dividers/light/03-inspector-closed-while-held.png) | [Closed](windows-arm64-125-reversible-dividers/dark/03-inspector-closed-while-held.png) |
| Files reopened under the same press | [Reversed](windows-arm64-125-reversible-dividers/light/04-files-reversed-while-held.png) | [Reversed](windows-arm64-125-reversible-dividers/dark/04-files-reversed-while-held.png) |
| Inspector reopened under the same press | [Reversed](windows-arm64-125-reversible-dividers/light/05-inspector-reversed-while-held.png) | [Reversed](windows-arm64-125-reversible-dividers/dark/05-inspector-reversed-while-held.png) |
| Both original widths restored | [Restored](windows-arm64-125-reversible-dividers/light/06-restored.png) | [Restored](windows-arm64-125-reversible-dividers/dark/06-restored.png) |

Windows restored the original input desktop, display mode (1024 × 768),
and 96 DPI. [Light measurements](windows-arm64-125-reversible-dividers/light/divider.json) ·
[Dark measurements](windows-arm64-125-reversible-dividers/dark/divider.json) ·
[Display mode](windows-arm64-125-reversible-dividers/display.json) ·
[Applied scale](windows-arm64-125-reversible-dividers/scale.json) ·
[Restored scale](windows-arm64-125-reversible-dividers/scale-restored.json) ·
[Bundle evidence](windows-arm64-125-reversible-dividers/package.json) ·
[Original capture artifact](https://github.com/stokaro/arcforge/actions/runs/47623773668/artifacts/15975939318)

The [loaded archive replay](../desktop-marquee/README.md#windows-11-arm64-at-125-percent)
covers outside-window marquee release and toolbar animation settings at the same scale.
