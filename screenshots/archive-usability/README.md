# Archive listing export and CP850

The export command selects its scope and format in **File → Export Listing**,
then opens the operating system's Save dialog. The previous custom export modal
has been removed. Properties remain in the existing Info inspector.

These are unmodified captures of the running application and its actual system
Save dialogs: AppKit on macOS, the Windows Common Item Dialog, and the GTK
FileChooser backend through the Linux desktop portal. The Windows/Linux
observers verify the dialog's connection to ArcForge, capture OS pixels including
native window chrome, then cancel that specific dialog and observe its closure.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| System Save dialog for full-archive CSV | [PNG](macos-26-aarch64-apple-darwin/01-native-listing-save.png) | [PNG](x86_64-pc-windows-msvc/01-native-listing-save.png) | [PNG](x86_64-unknown-linux-gnu/01-native-listing-save.png) |
| Completed export of 13 records | [PNG](macos-26-aarch64-apple-darwin/02-listing-exported.png) | [PNG](x86_64-pc-windows-msvc/02-listing-exported.png) | [PNG](x86_64-unknown-linux-gnu/02-listing-exported.png) |
| CP850 selected; resolved name and verified payload | [PNG](macos-26-aarch64-apple-darwin/03-cp850-fallback.png) | [PNG](x86_64-pc-windows-msvc/03-cp850-fallback.png) | [PNG](x86_64-unknown-linux-gnu/03-cp850-fallback.png) |

## Native Save dialogs

### Windows — Common Item Dialog

![Actual Windows Save dialog for a CSV listing](x86_64-pc-windows-msvc/01-native-listing-save.png)

### Linux — GTK desktop portal

![Actual Linux GTK portal Save dialog for a CSV listing](x86_64-unknown-linux-gnu/01-native-listing-save.png)

### macOS — AppKit Save sheet

![Actual macOS Save sheet for a CSV listing](macos-26-aarch64-apple-darwin/01-native-listing-save.png)

## Source and capture environment

The three gallery jobs in [native CI run #54](https://github.com/stokaro/arcforge/actions/runs/46170908951)
completed their native captures from clean PR merge commit `668dcee88cf1be22942f6d333238e9b584e52da8`.
Its tree, `ab2dba6b1a41246635aabc1313017def843bca32`, is identical to the
[implementation commit](https://github.com/stokaro/arcforge/tree/0946b5ae825a3304cbb5eda2435dc8fcc9aaff15).
This source incorporates main's ZIP filename-evidence changes and their gallery
from #129/#130. The gallery pins the source and helper used for each capture;
later changes to the Windows observer are validated by their own CI runs.

The capture build uses the production Glow renderer with the development-only
`native-capture` feature, debug profile, light theme and scale 1. Images were
copied byte for byte after checking the artifact, PNG and metadata SHA-256
digests. No post-capture crop, compositing, redrawing or added frame was applied.

| Platform | Save dialog | Export/CP850 workspace | Runtime and provenance |
| --- | --- | --- | --- |
| macOS 26.7.2 ARM64 | 1280 × 884, actual AppKit sheet and parent window | 1280 × 884, including native titlebar/toolbar | Hosted desktop; [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | 611 × 473, actual Common Item Dialog with Windows frame | 1024 × 768 client area | Hosted desktop; CI-only Mesa llvmpipe/WGL; [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | 1098 × 847, actual GTK FileChooser with Openbox frame | 1280 × 800 X11 client area | Ubuntu 24.04 runner, Xvfb, Openbox, isolated D-Bus, GTK portal and Mesa; [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

The JSON records source/tree identity, artifact and image hashes, fixture
provenance, binary identity, OS, application renderer/fonts, and observed state.
Native dialog records identify the capture API, windows, owning process and
dimensions. Windows/Linux records also include the helper source hash and
observed cancellation.
Linux records prove that the portal's dialog has an ArcForge transient parent;
Windows records prove the same-process owner chain and native file-dialog controls.

The Linux wrapper configures GTK only for its isolated CI desktop. The shipping
application requests the desktop portal, which selects the installed desktop's
FileChooser backend. These images establish the recorded GTK/X11 environment;
Wayland, KDE and physical-GPU behavior are outside this capture run.

## Observed appearance and remaining differences

All three Save dialogs show the archive, full-archive scope and CSV format.
The filename field, destination navigation and Cancel/Save controls are visible.
The macOS sheet's longer suggested filename scrolls within its native field.
After cancellation, the harness prepares another listing and captures the real
completed export with 13 records in the status bar and Info inspector.

The completed-export scene supplies its destination through the capture
controller. It verifies the worker result; accepting a path by clicking the
system Save button is outside this scenario. The preceding native-panel scene
separately verifies dialog appearance, ownership and cancellation on every OS.

The CP850 scene uses the existing Settings controls and shows
`CP850 (DOS Latin-1)`, the resolved `Søren.txt` name, the complete fixture payload
and verified CRC32 `3ac23236`. Settings overlaps the left part of the table;
the selected name remains visible in the inspector. These existing Settings
controls are portable egui content. The export flow adds no custom modal.

Against the [BetterZip reference inventory](../../docs/reference/betterzip-6.md),
the workspace retains its compact toolbar, outline, aligned inspector and
approximately 18/49/33 pane proportions. Native AppKit chrome is visible on
macOS; Windows/Linux retain the existing portable workspace controls. At the
Windows workspace's 1024-pixel width the Kind column clips and Ratio is outside
the visible table. The macOS Modified column clips the timestamp edge. Linux
shows the five table columns at 1280 pixels. These existing limitations remain
open; the captures do not establish full BetterZip visual or native-control parity.

## Reproduce

Use the platform setup in [native GUI captures](../../docs/native-captures.md).
On Linux, run `scripts/run_linux_gui_capture.sh` with an explicit native target
and a new output directory. The harness creates the independent UI fixture,
stages the Guide-to-Handbook rename and image deletion, then saves a new ZIP.
Its 13 retained records are the source for listing export.

Scene **14-listing-save-panel** selects full-archive CSV and waits for the actual
owned system dialog before capturing OS pixels. It cancels that dialog.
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
