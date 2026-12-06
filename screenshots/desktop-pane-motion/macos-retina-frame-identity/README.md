# macOS Retina pane frame identity

On hosted macOS 26.7.2 ARM64 (25G332), the empty ArcForge workspace ran on a
2× virtual Retina display using Metal. Six replays ran the clean release
package at `34db4c7f` alongside six replays with the same product sources and
diagnostic instrumentation. Reduce Motion was temporarily off for all trials
and returned to its original setting afterward.

The [original diagnostic frame](01-traced-empty-window.png) shows the frame
identifier near the bottom center. The trail of marked surfaces was read
from ScreenCaptureKit images and matched to host-clock records of the
application layout and Metal present call. The application's layout widths
and the visible divider positions are recorded separately. The [transition records](transitions.json)
include both the packaged controls and marked trials.

All 12 trials reached all four endpoints. In the marked trials, each of
1,591 complete images decoded successfully and 197 distinct surface IDs
paired with a recorded layout and present call. The first changed width
matched the corresponding application width to within 0.234 points for all
24 marked transitions. Several trials in both groups showed too few
intermediate Inspector widths for smooth motion.

## The slowest marked Inspector opening

| Observation | Result |
| --- | ---: |
| Input to first composed width change | 588.386 ms |
| AppKit command to application layout | 63.164 ms |
| Layout to Metal present call | 18.401 ms |
| Duration of the Metal present call | 1.066 ms |
| Metal present return to the first composed image with the new ID | 465.952 ms |
| Complete images containing the previous surface during the interval | 18 |
| Longest pixel-buffer acquisition in the interval | 39.981 ms |
| Longest delay from a captured image timestamp to its callback | 43.852 ms |

The first changed Inspector width was 39.5 points in the captured image and
39.641 points in the recorded layout. In this trial, the next repaint request
reached the event loop 349.822 ms after the first present call began. The
repaint-request delay and the time until a new image appeared are separate
observations. The image timestamps describe the hosted ScreenCaptureKit
stream. The marker may increase delivery of complete images when the
unmarked pixels would stay the same. Physical Retina cursor-to-divider
timing and the cause of the delay remain open in [#478](https://github.com/stokaro/arcforge/issues/478).

## Reproduce the measurement

The [pinned workflow](https://github.com/stokaro/arcforge/blob/f565fe5d92ae9da27604f100fab32986e3f353f9/.github/workflows/macos-retina-pane-timeline-478.yml)
verifies the clean package, adds instrumentation to a separate source export,
and records both versions on the same display. The
[original trace archive](https://github.com/stokaro/arcforge/actions/runs/47643762925/artifacts/15985496975)
contains the build records, timing, complete frame IDs, observer data and
screenshots. To rebuild the transition summary from that archive, run
`python3 -B scripts/summarize_macos_frame_timeline.py <trace-directory> --require-event-loop --require-metal-hal --require-composed-ids`
using the [reviewed reducer](https://github.com/stokaro/arcforge/blob/c7584fc86648d8e849056ac4792544dc430c95e3/scripts/summarize_macos_frame_timeline.py).

## Direct redraw comparison

The [same-binary comparison](https://github.com/stokaro/arcforge/actions/runs/47645550920/artifacts/15985629191)
alternated six replays using the existing request queue with six also issuing
direct redraw requests for immediate root repaints. All 24 transitions paired
in each group. The direct group recorded 434 direct requests. Two trials in
each group had too few intermediate Inspector widths.

| Pane action | Existing request queue, median / maximum | With direct redraw, median / maximum |
| --- | ---: | ---: |
| Close Files | 111 / 187 ms | 131 / 203 ms |
| Open Files | 96 / 124 ms | 100 / 192 ms |
| Close Inspector | 178 / 260 ms | 214 / 250 ms |
| Open Inspector | 197 / 254 ms | 162 / 493 ms |

The table measures input to the first composed width change. Direct redraw
shortened the median Inspector opening, while that action's slowest result
became longer and the other medians increased. The replay did not establish
an improvement in motion, so direct redraw remains a diagnostic only.
