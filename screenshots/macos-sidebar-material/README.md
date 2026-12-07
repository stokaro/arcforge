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
