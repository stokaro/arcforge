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
