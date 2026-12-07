# macOS sidebar material

## Baseline reproduction for #474

The clean ARM64 package at `77c4f90f68252c473c5475193300f390337344fa` ran on
hosted macOS 26.7.2 (25G332) with a 2× Retina display. Both panes were open in
an empty 900 × 660 point workspace. The original 1800 × 1320 pixel images
include the AppKit window frame. A separate native window behind ArcForge drew
one of two solid colors. A nonoverlapping control window received a real
pointer click to deactivate ArcForge. The observer verified foreground
ownership during each composed capture.

| Appearance | Bright backing | Dim backing | Files and Inspector sample |
| --- | --- | --- | --- |
| ArcForge Light | [Window](baseline/light/light-active.png) | [Window](baseline/light/dark-active.png) | 255.00 on both backgrounds |
| ArcForge Dark | [Window](baseline/dark/light-active.png) | [Window](baseline/dark/dark-active.png) | 35.91 on both backgrounds |
| Separate AppKit control, Aqua | [Window](baseline/light/light-native-control.png) | [Window](baseline/light/dark-native-control.png) | 227.62 → 210.19 |

The background patch measured 243.04 and 33.11 on the 0–255 sRGB luma scale.
The Files and Inspector samples stayed flat through deactivation and
reactivation. The reference window used an unmodified `NSVisualEffectView`
with sidebar material and behind-window blending. It used Aqua in both jobs.
Its backdrop response confirms that blur was available in the tested session.
This reproduces the problem on the packaged macOS 26 build.

The disposable session verified and temporarily disabled Reduce Transparency,
then restored the original enabled setting. See the [baseline workflow and
build provenance](https://github.com/stokaro/arcforge/actions/runs/47859595584)
and the sampled values for [Light](baseline/light/replay.json) and
[Dark](baseline/dark/replay.json).

## Transparent window backing experiment

On the same hosted macOS release and display scale, candidate `320c3f69`
changed only the macOS 26 window background to clear. The central archive
sample remained constant throughout each replay. Both Files and Inspector
responded equally to the change in backdrop within each appearance.

| Appearance | Bright, active | Dim, active | Bright, inactive | Dim, reactivated |
| --- | --- | --- | --- | --- |
| Light | [227.62](candidate/light/light-active.png) | [210.19](candidate/light/dark-active.png) | [233.34](candidate/light/light-inactive.png) | [210.19](candidate/light/dark-reactivated.png) |
| Dark | [94.49](candidate/dark/light-active.png) | [46.64](candidate/dark/dark-active.png) | [47.94](candidate/dark/light-inactive.png) | [46.64](candidate/dark/dark-reactivated.png) |

Light passed the replay. Dark turned from 46.64 to 47.94 on deactivation over
the dim backdrop, below the replay's 2-point luma cutoff. Its active tint
returned after focus was restored. The images also show the contrasting
backdrop around the inset Files sidebar. The clear backing experiment has
not been adopted in ArcForge.

See the [candidate build and replay](https://github.com/stokaro/arcforge/actions/runs/47860678503)
and the [Light](candidate/light/replay.json) and [Dark](candidate/dark/replay.json)
reports. A separate [plain AppKit replay](https://github.com/stokaro/arcforge/actions/runs/47861753509)
measured identical Aqua sidebar samples with the clear and opaque window fills.
Its Dark Aqua job stopped while locating Reduce Transparency in System Settings.

## AppKit semantic items without the explicit effect view

Candidate `b3137099` used plain pane content views inside the semantic split
items on macOS 26, with the system window background. Both appearances
stayed flat in ArcForge. The matching plain Dark Aqua control measured 94.49
and 46.64 on the two active backdrops, and 47.94 on both when inactive.
The latter reproduces the clear-window ArcForge values above, including the
1.30-point difference on the dim backdrop. The clear window still exposed
an edge around the inset Files sidebar. Neither experiment has been adopted.
[Same-appearance AppKit control](https://github.com/stokaro/arcforge/actions/runs/47864720211)

## System background in the native split view

On macOS 26 the Files sidebar sits inside the window frame. ArcForge
keeps `NSWindow.backgroundColor` clear for live pane material and paints
`NSColor.windowBackgroundColor()` in the native split view to fill the inset.
[AppKit behind-window blending](https://developer.apple.com/documentation/appkit/nsvisualeffectview/blendingmode-swift.enum/behindwindow)

The test package at `7c0beade2165f6e060bbab6b42fd01c419e0b7fc` has the same
product sources, dependency inputs, and assets as the change at `3494e8c0`.
It replays the empty 900 × 660 pt workspace on hosted macOS 26.7.2 ARM64 at
measured 2× Retina, with an independent bright or dim AppKit window behind it.
The 1800 × 1320 pixel images are original composed window regions.

| Appearance | ArcForge with the split backing | Largest median luma change across the straight edge strips |
| --- | --- | ---: |
| Light | [Dim backdrop](split-backing/01-light-with-dim-backdrop.png) | 17.92 |
| Dark | [Bright backdrop](split-backing/02-dark-with-bright-backdrop.png) | 52.99 |

The edge sweep reads each straight row or column separately and excludes the
rounded outer corners. With clear backing alone, the Files inset had rows and
columns that changed by about 200 luma points between the two backdrops. Over
the split view's background, the smaller changes include the active sidebar
shadow. With the window inactive, the sampled Files inset pixels matched the
archive background. The active, inactive, and reactivated samples inside
both panes matched the plain AppKit effect in each appearance.

Command-B hid and reopened Files, and Command-I hid and reopened Inspector.
The archive filled the previous pane area and each pane returned to its
measured active tint after reopening. [Files hidden](split-backing/03-files-hidden.png) ·
[Files restored](split-backing/04-files-restored.png)

The initial run collected the complete product and control samples before
its constant-edge assertion rejected the variable shadow. The final replay
sweeps the straight edges, exercises both panes, and checks the actual
focused window before comparing each state. Both appearances passed.
[Final native run](https://github.com/stokaro/arcforge/actions/runs/47890324533) ·
[Light report](split-backing/light-replay.json) · [Dark report](split-backing/dark-replay.json)
