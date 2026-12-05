# macOS workspace pane presentation

The [persistent Metal replay](persistent-metal/README.md) records the
later root-surface fix on macOS 15 and 26.

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47414752010)
ran the release-profile binary from source `14527d99fe2c55632cb3a35dddd829df1dff3761`.
The two independent sessions ran on ARM64 macOS 26.7.2 (25G332) with the
light appearance, a 994 × 676 point ArcForge window, and a 1024 × 768
display at 1× and 60 Hz. The [display report](display.json) records that
the runner offered no HiDPI mode.

Build the product with `cargo build --locked --release --target
aarch64-apple-darwin -p arcforge`. The [driver](https://github.com/stokaro/arcforge/blob/df9aedfe/scripts/check_macos_loaded_divider_motion.swift)
uses the original archive from `scripts/generate_ui_fixture.py --images` and
the isolated Files roots from `scripts/prepare_macos_divider_probe.py`.
It captures compositor frames with ScreenCaptureKit while real Quartz
input drags both dividers inward and outward twice. It then uses native
input and accessibility to open Settings and Preview, activate Hex,
and return focus to the archive.

Each value below is the absolute change from the first composed frame's
fixed offset between the two pixel features. Files compares the header
and archive table edges. Inspector compares the selected AppKit segment
and the archive table edge. The calculation uses only frame timestamps
within the held-drag interval for the corresponding pane. p95 uses
nearest rank.

| Renderer and run | Files samples | Files p95 / max (pt) | Inspector samples | Inspector p95 / max (pt) |
| --- | ---: | ---: | ---: | ---: |
| [Glow comparison](https://github.com/stokaro/arcforge/actions/runs/47375082380), pass 1 | 89 | 17 / 24 | 93 | 17 / 44 |
| Glow comparison, pass 2 | 151 | 11 / 18 | 74 | 20 / 20 |
| [Production candidate, pass 1](metal-1/motion.json) | 157 | 0 / 0 | 117 | 1 / 1 |
| [Production candidate, pass 2](metal-2/motion.json) | 139 | 0 / 0 | 127 | 1 / 1 |

The earlier comparison uses the prototype's Glow path on the same recorded
OS and window geometry. Auxiliary-window reports from the production candidate
confirm Settings focus, Preview accessibility and Hex activation, archive
focus return, and accessible tabs after reopening Preview.

| Original capture | Pass 1 | Pass 2 |
| --- | --- | --- |
| Composed workspace and Inspector | [Frame](metal-1/inspector-largest-observed-gap.png) | [Frame](metal-2/inspector-largest-observed-gap.png) |
| Detached Preview in Hex | [Frame](metal-1/detached-preview-hex.png) | [Frame](metal-2/detached-preview-hex.png) |
| Native Settings | [Frame](metal-1/native-settings.png) | [Frame](metal-2/native-settings.png) |
| Accessibility and focus checks | [Report](metal-1/auxiliary-windows.json) | [Report](metal-2/auxiliary-windows.json) |

The restrained divider and Inspector tab stay aligned in the reviewed
workspace frames. The narrow outline shows Name and Modified, with the
native command overflow visible. The composed frame includes the
ScreenCaptureKit sharing indicator in the caption. The Inspector shows
archive properties because the test leaves it open without selecting a
file during the drag. The Hex window retains readable monospaced text
and both preview tabs. This recording covers live divider motion at 1×.
The pane-toggle animation gate, Retina visuals, and older macOS builds
have separate acceptance checks.

## Physical Retina pane toggles

The light workspace ran on an ARM64 Mac with macOS 27.2.1 at Retina 2×.
Source `b6ec8d10190c2c371185622a7c38123a45af507e` was clean. Build with
`cargo build --locked --offline --release -p arcforge --bin arcforge --features native-capture`
and generate `workspace-demo.zip` with `scripts/generate_ui_fixture.py --images`.
Start the built executable with `--capture-native <new-client-directory> -- <fixture>`.
After each `.ready` file for `01-text-preview`, `61-compact-toolbar`, and
`62-zoomed-workspace` appears, acknowledge it with the matching `.continue`
file. Read `63-pane-motion.json` before advancing to subsequent scenarios.

Scene 63 uses the AppKit toolbar and View menu and exercises the Command-B
reversal. The driver requires archive focus, the original Guide.txt preview with
verified CRC32, and restoration of both pane widths. The stable frame is
2560 × 1600 client pixels at 1280 × 800 window points. The existing macOS
motion setting allowed animation and stayed unchanged. The fixture ZIP was
byte-identical after all four attempts.

| Measured outcome | Completed attempt 3 | Completed attempt 4 |
| --- | ---: | ---: |
| Intermediate updates per full transition | 28–44 | 29–49 |
| Full transition duration | 250.93–257.24 ms | 251.23–260.10 ms |
| Longest interval between changed workspace frames | 21.51 ms | 23.52 ms |
| Inspector closing, longest interval | 16.73 ms | 16.53 ms |

The first attempt reached the zoomed workspace and stopped in Scene 63
when the capture reported lost archive focus. The second stopped in the same
scene because no intermediate update was observed while Inspector closed.
Neither failure yielded a timing trace. Their causes remain unverified. The timings above
come from changed workspace frames recorded by the renderer. Compositor
presentation intervals and held-drag seam alignment on the physical display
remain open. The client images include the local Files pane and stay on the
physical Mac. [Measured traces and all four outcomes](physical-retina-pane-toggles.json)

### Intermittent Metal wait

A local build from the same source logged the current probe trace before
returning an error and timed the Metal paint call and resize-state update. The
instrumentation did not change rendering or scheduling. Run the same Scene 63
on the physical Retina display. Watch elapsed time around
`Painter::paint_and_update_textures` and compare it with its GPU wait duration.
During the zoomed workspace acknowledgment, sample the capture process with
`sample PID 3 5 -file <report>`.

Five of eight attempts in the initial trace-only series skipped a transition.
All eight attempts in the series with paint timing skipped a transition.
The trace jumped directly between the boundary widths across an interval just
over one second. On the slow frames, GPU waits took approximately 1.002
seconds and accounted for nearly the whole time spent painting.

The process samples caught the ArcForge main thread in
`CAMetalLayer nextDrawable` during the stall. The renderer waits for a Metal
drawable before the next pane layout can run. This locates the measured stall
while leaving the cause of the delayed drawable and the remedy open. The
sample summary omits process identifiers, memory addresses, and local paths.
[Measured failures and blocking stack counts](physical-retina-pane-diagnostics.json)

In a same-binary comparison on the same display, the normal dynamic policy
completed one of eight attempts. Keeping the main surface transactional for
its lifetime completed eight of eight. The longest interval with the persistent
policy was 20.58 ms. This keeps both AppKit transaction presentation and the
transactional three-drawable pool steady, so the comparison does not isolate a
change in either one. The local binary contained the timing diagnostics and
selected the persistent policy before the first paint. All tries left the
fixture byte-identical.

### Implementation replay

The release-profile implementation candidate `19910808` completed 15 of 16
separate physical Retina runs in the same scene. A first run stopped on the
archive-focus assertion. The eight-run repeat completed in full. The longest
interval between changes during any completed transition was 15.32 ms. There
was no observed one-second stall in either set. The test kept the preview's
verified bytes and both pane widths on every completed run. The ZIP remained
byte-identical across all runs. The compositor and held-drag checks are
separate.
