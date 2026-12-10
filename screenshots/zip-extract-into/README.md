# Extract into an existing folder

The extraction sheet places the items **Directly in** the chosen folder when
everything to extract is inside one top-level item, and **In a new folder**
when there are several. For Directly in it offers what to do with items that
already exist. With Ask, the extraction stops before writing anything, and
the sheet lists every item in the way with a choice per row.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| Documents selected, Directly in “Projects” proposed with Ask and Merge | [AppKit sheet](appkit-extraction-form/01-appkit-extraction-options.png) | [Win32 dialog](win32-extraction-form/01-win32-extraction-options.png) | [Workspace form](x86_64-unknown-linux-gnu/01-extract-directly-in-options.png) |
| Two existing files listed, Keep both chosen for one, Extract unavailable | [AppKit sheet](appkit-conflict-review/01-appkit-conflict-review.png) | [Win32 dialog](win32-conflict-review/01-win32-conflict-review.png) | [Workspace form](x86_64-unknown-linux-gnu/02-extract-existing-items-list.png) |

![The AppKit list of existing items on macOS 26](appkit-conflict-review/01-appkit-conflict-review.png)

The sections below give each native window's source and replay. Linux keeps
the workspace form, a [recorded exception](../../docs/verification/native-controls.md#drawn-controls).
The [matched workspace states](../workspace-native-states/README.md#conflicts-passwords-recovery-and-fresh-start)
repeat scenes 35 and 36 on all three systems from one later commit.

The [per-file action menu gallery](conflict-menu/README.md) shows the native
choices on macOS and Windows and the in-window menu on Linux.
The [extraction options gallery](options-menu/README.md) shows the file policy
menu before extraction starts.

## AppKit extraction options

![AppKit extraction options with Documents selected](appkit-extraction-form/01-appkit-extraction-options.png)

On macOS, the options open as a document-modal sheet attached to the archive.
Scene 35 shows the selection, destination, layout, and file and folder policies.
Scene 36 activates Continue in AppKit, accepts the native Extract confirmation,
and [shows the two destination conflicts](appkit-extraction-form/02-conflicts-after-appkit-extraction.png).
The capture chooses Keep both for the README and checks that the destination
stays untouched.

The [macOS 26 ARM64 run](https://github.com/stokaro/arcforge/actions/runs/47796227097)
built [checkout `08862b96`](https://github.com/stokaro/arcforge/commit/08862b96dd428f7b345da8fc7f62aa39a0234272),
whose application code matches `20a76112`. It used Metal in light mode.
The first image shows the owned AppKit sheet composed over the archive. The
second shows the workspace chrome and the conflict list, which that build
still drew; the next section shows its AppKit sheet. The [capture record](appkit-extraction-form/capture-provenance.json)
identifies the build, parent and sheet windows, scale, and PNGs.

## AppKit conflict review

![The native AppKit conflict sheet with Keep both selected for README.txt](appkit-conflict-review/01-appkit-conflict-review.png)

The native conflict sheet lists both existing files. The replay selects the
README and chooses Keep both through the AppKit popup. Extract stays
unavailable while Release-notes.md needs a decision. The destination and
source archive stay untouched.

The [macOS 26 ARM64 run](https://github.com/stokaro/arcforge/actions/runs/47805829708)
built [checkout `5ace9be0`](https://github.com/stokaro/arcforge/commit/5ace9be04a1018fdba2fd0c0dfd76e80cc1c5c84),
whose application code matches `49491ecd`. The image shows the owned AppKit
sheet composed over its archive window, in light mode at 1×. The
[capture record](appkit-conflict-review/capture-provenance.json) links the
options, confirmation, and conflict windows to their archive owner.

The [open AppKit choice menu](appkit-conflict-review/02-appkit-conflict-choice.png)
shows all four file actions and the check mark beside Keep both. The observer
captured the menu owned by the active AppKit conflict sheet from product
source `a10abb15`. The 182 × 130 pixel light frame passed visual inspection.
The observer verified the four choices and pressed Escape. The menu closed
and the conflict sheet stayed open with the destination untouched.
[Hosted capture](https://github.com/stokaro/arcforge/actions/runs/47837712632) ·
[Choice provenance](appkit-conflict-review/choice-provenance.json)

## Win32 extraction options

![Owned Win32 extraction options with Documents selected](win32-extraction-form/01-win32-extraction-options.png)

On Windows, the options open in an owned dialog with system controls. The
desktop replay expands and collapses the extraction limits, verifies that
Continue is disabled for an invalid folder name, and selects Directly in
“Projects” before activating Continue. The [native Extract Confirmation
dialog](win32-extraction-form/02-win32-extraction-confirmation.png) opens
with the same owner. Scene 36 then checks the two conflicts, chooses Keep both
for the README, and verifies that the destination stays untouched.

The [Windows x64 run](https://github.com/stokaro/arcforge/actions/runs/47804513625)
built [checkout `7e0cb41d`](https://github.com/stokaro/arcforge/commit/7e0cb41d6e6440c0233704a2566224eced424e3f),
whose application code matches `626aeee4`. Both images were captured from
the interactive desktop at 96 DPI in light mode. The [capture
record](win32-extraction-form/capture-provenance.json) identifies the fixture,
build, owner and dialog windows, and original PNGs.

## Win32 conflict review

![Owned Windows conflict review with Keep both selected for README.txt](win32-conflict-review/01-win32-conflict-review.png)

The Windows review uses a system list and combo boxes. The observer chooses
Keep both through the selected row's combo box and verifies that Extract
stays disabled. ArcForge records the same two conflict paths and the one
decision against that window, with the destination and archive untouched.

The [Windows x64 run](https://github.com/stokaro/arcforge/actions/runs/47808399769)
built [checkout `1d0c5f39`](https://github.com/stokaro/arcforge/commit/1d0c5f393b75e779480d58bcbbbfada3a6f9ff8d),
whose application code matches `f31907ee`. The [capture
record](win32-conflict-review/capture-provenance.json) identifies the original
dialog pixels at 96 DPI, the app and owner windows, and the workspace result.

The [open native choice list](win32-conflict-review/02-win32-conflict-choice.png)
shows all four file actions with Keep both selected. The observer verified the
list belonged to the same foreground dialog. Closing the list left the partial
decision intact, kept Extract disabled, and left both existing files untouched.
The 298 × 62 pixel frame is the native list at 96 DPI in light appearance. The
[choice replay](https://github.com/stokaro/arcforge/actions/runs/47834221738/job/146680712308)
used product source `a10abb15`. [Choice provenance](win32-conflict-review/choice-provenance.json)

## Extraction progress and cancellation

| macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- |
| [Owned AppKit progress sheet](progress/01-macos-extraction-progress.png) | [Owned Win32 progress dialog](progress/02-windows-extraction-progress.png) | [Workspace progress form](progress/03-linux-extraction-progress.png) |

ArcForge checks the fixture destination with an indeterminate progress
indicator. The replay activates the platform's Cancel action. The worker
returns cancellation for the displayed stage, and the archive stays open
with its original ZIP and destination bytes intact. macOS and Windows
show the owned native progress windows. The Linux client image shows the
workspace form after its opening animation.

The [three-platform run](https://github.com/stokaro/arcforge/actions/runs/47815757007)
built [checkout `b04da54e`](https://github.com/stokaro/arcforge/commit/b04da54e4b0c5a3363e4eae5555eaa80541ff2c8),
whose application code matches `dff28ea5`. The [capture
record](progress/capture-provenance.json) identifies the fixture, exact PNGs,
window ownership, and cancellation results from scenes 112 and 113.

A separate macOS replay used the physical keyboard path for this sheet.
Quartz sent Escape only after the observer confirmed the foreground
ArcForge window and its exact owned progress sheet. The replay disabled
the observer's button activation so the keyboard event had to cancel the
worker. The result retained the same archive snapshot and progress stage.
The ZIP and destination were unchanged. [Keyboard result](progress/macos-keyboard-replay.json) ·
[Probe source and run](https://github.com/stokaro/arcforge/actions/runs/47822136094)

## Earlier cross-platform captures

The macOS and Linux images came from [native CI run 46235041272](https://github.com/stokaro/arcforge/actions/runs/46235041272), which
built the PR merge checkout `f5fda1410787013652400c86ab75d365115a6348`. Its
tree, `da5b56302830`, is the tree of PR head
[`55e6758c5390`](https://github.com/stokaro/arcforge/tree/55e6758c5390066ce60bf4d6d1e2405ccabdb214).
The Windows images were replaced from
[native CI run 46252069113](https://github.com/stokaro/arcforge/actions/runs/46252069113),
which built the PR #170 merge checkout `1c7cefcebe35d896ce17c3e060e1c3b0852af976`.
Its tree, `936a5575a696`, is the tree of PR head
[`9fa2fb84a0e5`](https://github.com/stokaro/arcforge/tree/9fa2fb84a0e50ff931a60e785a5f48a920728955).
The capture build uses the production Glow renderer with the
development-only `native-capture` feature. Each image uses light mode at
scale 1.

| Platform | Rendered area | Provenance |
| --- | --- | --- |
| macOS 26.7.2 ARM64 | 1280 × 884 including AppKit titlebar and toolbar | [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | 1024 × 768 client area | [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | 1280 × 800 X11 client area | [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

The scenes continue from New Folder (scene 34), so the status bar still
counts the staged move and new folder. The capture creates
`extract-into/Projects/` next to the fixture with older copies of
`Documents/README.txt` and `Documents/Release-notes.md`, selects Documents
and opens the sheet for that folder. The first image shows the proposal and
the hint "Everything is inside “Documents”". The Where row cuts the path at
its start, so the folder name stays visible. The second image is taken after
Extract stopped at the two files: the list names them, says what is there,
and counts one of two choices; Extract stays unavailable until both have
one. The validators require exactly these rows and the folder unchanged.

On Windows the Where path now shows single backslashes (#159). The one
forward slash in it is real: the CI harness joins its temporary folder and
the target name with `/`, and Windows accepts both separators.

Known differences: the narrower Windows window lets the sheet cover part of
the contents table and inspector. The options and the conflict list in these
earlier frames were drawn by the application on every OS. macOS and Windows
now use the AppKit sheets and owned Win32 dialogs shown above (#166). Linux
keeps the workspace form, a [recorded exception](../../docs/verification/native-controls.md#drawn-controls).

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/extract-into` in a
[supported desktop session](../../docs/native-captures.md) to repeat the
capture. Scenes 35 and 36 of the full sequence produce these images.
