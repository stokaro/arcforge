# Archive listing export and CP850

The export command selects its scope and format in **File → Export Listing**,
then opens the operating system's Save dialog. The previous custom export modal
has been removed. Properties remain in the existing Info inspector.

These images are unmodified captures from the running application. The macOS
Save sheet is an observed, owned `NSSavePanel`; the export outcome on every OS
comes from the real archive worker. The outcome harness supplies its destination
before a chooser opens, so the Windows/Linux images do not establish native
picker interaction.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| System Save dialog for full-archive CSV | [PNG](macos-26-aarch64-apple-darwin/01-native-listing-save.png) | Picker interaction not captured | Picker interaction not captured |
| Completed export of 13 records | [PNG](macos-26-aarch64-apple-darwin/02-listing-exported.png) | [PNG](x86_64-pc-windows-msvc/02-listing-exported.png) | [PNG](x86_64-unknown-linux-gnu/02-listing-exported.png) |
| CP850 selected; resolved name and verified payload | [PNG](macos-26-aarch64-apple-darwin/03-cp850-fallback.png) | [PNG](x86_64-pc-windows-msvc/03-cp850-fallback.png) | [PNG](x86_64-unknown-linux-gnu/03-cp850-fallback.png) |

![Actual macOS Save sheet for a CSV listing](macos-26-aarch64-apple-darwin/01-native-listing-save.png)

## Source and capture environment

The [native CI run](https://github.com/stokaro/arcforge/actions/runs/46166956034)
checked the clean PR merge commit `752e44d78c4df2607a62ffad388a3b0cfc2fc7cd`.
Its tree, `8f06318de37f78454edf833a9f9fcffbc84e9a1a`, is identical to the
[implementation commit](https://github.com/stokaro/arcforge/tree/532a898b2a64d55cf334ff849e481a609d11a733).
The screenshots/provenance commit adds documentation and images only.

The capture build uses the production Glow renderer with the development-only
`native-capture` feature, debug profile, light theme and scale 1. Images were
copied byte for byte after checking the artifact, PNG and metadata SHA-256
digests. No crop, compositing, redrawing or added window frame was applied.

| Platform | Captured area | Runtime and provenance |
| --- | --- | --- |
| macOS 26.7.2 ARM64 | 1280 × 884, including actual AppKit titlebar/toolbar and native sheet | Hosted desktop; [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | 1024 × 768 client area, excluding OS chrome | Hosted desktop; CI-only Mesa llvmpipe/WGL; [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | 1280 × 800 X11 client area, excluding OS chrome | Ubuntu 24.04 runner, Xvfb and Mesa; [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

The JSON records source/tree identity, artifact and image hashes, fixture
generators, binary identity, OS, renderer, fonts, dimensions, scale and the
observed readiness state. Desktop focus, physical-GPU behavior, Wayland and
Windows/Linux Save-picker interaction are outside these captures.

## Observed appearance and remaining differences

The native macOS Save sheet shows the archive, full-archive scope and CSV format.
Its native filename field, destination control and Cancel/Save buttons are
readable. The longer suggested filename scrolls within the native field; the
window is not an egui reconstruction. After cancellation, the harness prepares
a new listing and captures the completed export with 13 records in the status
bar and Info inspector.

The CP850 scene uses the existing Settings controls and shows
`CP850 (DOS Latin-1)`, the resolved `Søren.txt` name, the complete fixture payload
and verified CRC32 `3ac23236`. Settings overlaps the left part of the table;
the selected name remains visible in the inspector. These are portable egui
Settings controls, not evidence of a native preferences window. The new export
flow introduces no application-painted modal.

Against the [BetterZip reference inventory](../../docs/reference/betterzip-6.md),
the workspace retains its compact toolbar, outline, aligned inspector and
approximately 18/49/33 pane proportions. Native AppKit chrome is visible on
macOS; Windows/Linux retain the existing portable workspace controls. At the
Windows capture's 1024-pixel width the Kind column clips and Ratio is outside
the visible table. The macOS Modified column clips the timestamp edge. Linux
shows the five table columns at 1280 pixels. These existing limitations remain
open; the captures do not establish full BetterZip visual or native-control
parity.

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/archive-usability`
inside a [supported desktop session](../../docs/native-captures.md). The harness
creates the independent UI fixture, stages the Guide-to-Handbook rename and
image deletion, then saves a new ZIP. Its 13 retained records are the source
for listing export.

On macOS, scene **14-listing-save-panel** selects full-archive CSV and waits for
the actual owned Save sheet before the OS screenshot. It cancels that sheet.
Scene **15-listing-exported** then prepares another export, supplies a new
destination through the controller and verifies the completed report, record
count, output length and CSV header before capturing the workspace.

Scene **16-cp850-fallback** opens the independently generated
[`python-cp850.hex`](../../tests/fixtures/python-cp850.hex) archive, initially
observes provisional CP437 `S¢ren.txt`, clicks the rendered Settings dropdown
and CP850 option, then waits for `Søren.txt` and the CRC-checked preview. The
declared UTF-8 `café.txt` entry and original archive bytes must stay unchanged.
The fixture generator is
[`scripts/generate_zip_fixture.py`](../../scripts/generate_zip_fixture.py).

For a manual export, open a ZIP and choose **File → Export Listing → Full
Archive / Current View / Selection → CSV… / Text…**, then choose a new filename
in the system Save dialog. Cancelling the dialog leaves the archive unchanged.
