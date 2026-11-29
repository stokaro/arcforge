# Extraction failures, native paths and unsaved-change alerts

Verification for [PR #168](https://github.com/stokaro/arcforge/pull/168), covering
[#158](https://github.com/stokaro/arcforge/issues/158),
[#159](https://github.com/stokaro/arcforge/issues/159) and
[#138](https://github.com/stokaro/arcforge/issues/138).

## Verified source

| Snapshot | Revision |
| --- | --- |
| Implementation base | `c41e49b79458e463fd9709acc5dd3850be6a82a3` |
| Published implementation | `9c51376a30518a3f45a7b197f7ba4ddf9d6d1a85` |
| Locally verified implementation tree | `9a83a47e198f54b1f037303830985d03abc95b21` |
| Latest native capture implementation | `88678df1984f164bbde5ee792e536d5b86fe2f67` |
| Latest locally verified tree | `a7846fd3e5da7aedc86b0f0725ba6f08c6246c8b` |

Local verification is recorded separately for the original implementation and
the corrective tree. Later verification documents and screenshot publication
are evidence updates, not the source of the tested binaries. Native capture
manifests record their own checkout SHA; a GitHub PR merge checkout may differ
from the published branch commit.

## Local verification

Environment: Linux x86-64, kernel 6.18.57, pinned Rust **1.100.1**, locked
dependencies and the required native build libraries.

The latest `cargo xtask check`, at tree `a7846fd3e5da7aedc86b0f0725ba6f08c6246c8b`,
completed with exit code **0**: **541 tests passed**, none failed. It also passed
formatting, scoped skill validation, dependency layers, license notices,
Clippy with warnings denied and workspace builds with all features. The core
and CLI remain independent of GUI dependencies.

| Focused check | Result |
| --- | --- |
| Core extraction suite | 39 passed, including 3 new storage-full cases |
| Native-path formatting and desktop propagation | 13 passed |
| Desktop storage-full report rendering | 1 passed |
| Latest Linux alert helper | 25 Python tests passed |
| Latest native-dialog acceptance gate | 5 Rust tests passed on Linux |

The original implementation tree and the intermediate corrective tree
`31fb7b013ab781c1958f83b4a9083ab5d91460bc` each passed a **540-test** full gate.
The latest gate adds a regression for compact native-alert image dimensions.
The original helper suite had 11 tests, then 18 after the first native
corrections; the current suite has 25. The Rust focused checks are subsets of
the workspace result, not extra tests to add to 541. Python tests run separately.

### Storage-full extraction

A test-only file sink fails the second write of the selected entry with
`io::ErrorKind::StorageFull`, after bytes have actually reached its file.
The three fixtures exercise a new destination, merging into an existing
destination, and replacing an existing file after an earlier replacement
succeeded. Assertions cover completed IDs, written-byte counts, the incomplete
entry and its `replacing` flag, retained completed/partial output, unchanged
original replacement content, source archive preservation and removal of
temporary replacement files. Subsequent entries remain unwritten.

The existing production handling passed these new regressions; no failing
baseline is claimed for this verification-only change. A separate desktop
test checks the **Extraction failed** heading, incomplete-file details and the
folder wording for both placements and replacement failure.

### Native path display

The initial formatter regression run observed **4 passes and 3 failures**:
Windows separators were doubled in ordinary paths, paths with controls and
paths containing unpaired surrogates. The corrected implementation and desktop
propagation suite passed all **13** focused cases. Coverage includes drive,
UNC and device paths, Unix literal backslashes and invalid bytes, Windows
unpaired UTF-16 surrogates, controls, directional overrides, bounded labels,
typed errors, extraction sheets/progress/reports and save-result messages.
Archive member-name escaping retains its existing behavior.

### Native alert capture helpers

Windows enables Common Controls v6 and validates the owned TaskDialog's
**Save**, **Don't Save** and **Cancel** controls. Linux identifies an exact
`zenity --question` child of the launched ArcForge process and checks its
process identity. Both capture paths cancel only the verified dialog.

Independent review identified a Linux cancellation race: zenity can exit
before X11 reports its window unmapped or destroyed. The helper now continues
to observe the window while requiring ArcForge to remain alive. The original 11 Python
tests cover ownership, bounded command inspection, the exit/unmap race,
timeout, reused process identity and disappearance of the application. These
tests exercise the helper's logic; native runtime evidence is recorded below.

The latest suite covers the actual window types and client-side decorations
observed on Linux. The Rust gate checks actual owned button handles and
accepts compact native alerts without reducing file-panel minimums or image
size limits. Independent review of the corrective changes reported no
confirmed findings.

## Native verification

### Latest accepted images

[Run 46251841962](https://github.com/stokaro/arcforge/actions/runs/46251841962)
at clean source `88678df1984f164bbde5ee792e536d5b86fe2f67` has successfully
completed the **Linux x86-64** and **Windows x86-64** native captures. Their
artifacts were downloaded and checked against the reported ZIP SHA-256
values. The published PNG bytes, dimensions and metadata hashes match the
producer manifests; downloaded fixture bytes match the recorded fixture hash.
All four images were inspected at native size.

The [six-image gallery](../../screenshots/native-alerts-and-paths/README.md)
combines these new frames with the two previously verified macOS 26 ARM64
frames from the initial run. Each platform retains its actual capture source:

| Platform | Source / run | Published evidence |
| --- | --- | --- |
| Linux x86-64 | `88678df…` / 46251841962 | 560 × 253 native GTK alert; 1280 × 800 extraction client frame |
| Windows x86-64 | `88678df…` / 46251841962 | 446 × 148 native TaskDialog; 1024 × 768 extraction client frame |
| macOS 26 ARM64 | `9fa371bc1c14a06f9dee37c7cf949d01d1826344` / 46248758164 | Two 1280 × 884 native-window frames |

Linux records the verified direct zenity child, exact `NORMAL` window type,
Motif hints `[3, 1, 0, 0, 0]`, zero frame extents, no GTK extents and equal
client/frame bounds. Its native GTK window uses client-side decoration and
has no server frame; nothing was composited onto it. Cancellation through
`WM_DELETE_WINDOW` was followed by observed window destruction.

Windows records the actual three visible, enabled, owned button handles,
labels Save / Don't Save / Cancel, IDs `[0, 0, 0]`, matching process IDs and
the verified active dialog. `BM_CLICK` on the verified Cancel handle closed
the dialog. Its extraction frame shows single backslashes in the visible
native suffix `\extract-into\Projects`; an earlier CI-generated prefix also
contains forward separators. The long path is intentionally abbreviated.

Both subsequent non-macOS scenes retain one staged rename and one deletion
in the same snapshot after Cancel. That next scene intentionally exercises
Save collision, so its reported save error is expected and staged edits
remain intact. The macOS subsequent Save-panel metadata also retains both
edits. The Windows/Linux extraction images are client frames without OS
chrome; the alert images are actual native windows. All published captures
use debug `native-capture` builds and the production Glow backend, separately
from release-bundle verification.

The latest workflow completed successfully: **all ten jobs passed**. This
includes the full checks, packaging, unpacked-bundle verification and native
capture sequence on all six release targets, the additional macOS 26 ARM64
capture, ZIP filename interoperability, target-manifest generation and the
complete release-bundle aggregation.

| Native target | Successful job | Native artifact |
| --- | --- | --- |
| Windows x86-64 | `141311682313` | `15306074835` |
| Windows ARM64 | `141311682351` | `15306313944` |
| Linux x86-64 | `141311682340` | `15306606375` |
| Linux ARM64 | `141311682280` | `15305908455` |
| macOS x86-64 | `141311682297` | `15306419586` |
| macOS ARM64 | `141311682393` | `15306512306` |
| macOS 26 ARM64 | `141311600989` | `15305788338` |

All seven native artifacts identify source `88678df1984f164bbde5ee792e536d5b86fe2f67`.
Release aggregation passed in job `141314666294`. Visual inspection claims
remain limited to the six published images, with their separate provenance.

### Earlier runs and corrective findings

PR #168 was merged before its initial native workflow completed. Follow-up
capture changes remain source-bound in the records above.

| Run / source | Observed result and next correction |
| --- | --- |
| [46248758164](https://github.com/stokaro/arcforge/actions/runs/46248758164) / `9fa371bc…` | All six full-check, package and unpacked-bundle smoke stages passed; all three macOS captures passed. Linux capture was blocked by Python bytecode files dirtying the checkout; Windows button discovery failed. |
| [46249790058](https://github.com/stokaro/arcforge/actions/runs/46249790058) / `10f49167…` | Three macOS captures and all six full checks/package verifications passed. Linux rejected the owned zenity question at its `DIALOG`-only type gate; Windows exposed labelled Button handles below `CtrlNotifySink` with ID 0. |
| [46250694922](https://github.com/stokaro/arcforge/actions/runs/46250694922) / `f2a11df0…` | The actual compact Windows alert required an alert-specific image minimum. Linux client-side decorations required a verified zero-extents path. These observations led to the latest source. |

The gallery retains [original failure stderr and provenance](../../screenshots/native-alerts-and-paths/README.md#retained-failure-diagnostics)
so the button-discovery and dialog-type rejection evidence survives artifact
expiration. Linux's relaxed window-type check remains restricted to the
verified direct question child without an actual transient parent. The
zero-extents case additionally requires the observed GTK/Motif/WM geometry
conditions. Windows revalidates the exact controls and owning UI thread before
cancellation. Process ownership, pixel-source and cancellation gates remain.

## Reproduction

From the repository root with the pinned toolchain and
[development prerequisites](../development.md):

```sh
cargo test --locked -p arcforge-core archive::extraction::tests
cargo test --locked -p arcforge-ui-egui native_path
cargo test --locked -p arcforge-ui-egui storage_full_reports_render_failure_and_placement
python3 -B -m unittest discover -s scripts -p test_capture_linux_dialog.py -v
cargo test --locked -p xtask native_dialog
cargo xtask check
```

On each native desktop host, follow the
[capture prerequisites and ownership checks](../native-captures.md), then run:

```sh
cargo xtask gui-capture --directory target/native-gui/alerts-and-paths
```

The output directory must be new. Scene `06-discard-prompt` must capture the
owned native alert and cancel it; the following scene verifies that staged
edits remain. Extraction scenes provide the Windows native-path evidence.

## Limits

The storage-full tests inject the filesystem write error; an extraction into
a genuinely full tmpfs was not run. Native-path formatting preserves units
while native paths remain available, but cannot recover units already lost
inside previously serialized, lossy core error strings. Native evidence is for
the recorded runner images and OS builds; Windows 10 compatibility and a
Wayland desktop session have not been established.
