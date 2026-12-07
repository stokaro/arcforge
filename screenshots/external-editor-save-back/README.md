# Save external edits back into an archive

Open `Documents/Guide.txt` from `workspace-demo.zip` in the default editor.
Save a change in the editor and return to ArcForge. **Update Archive** stages
the change to the original entry. **Ignore Once** skips this save and continues
watching. **Stop Watching** leaves the edited copy available.

![AppKit sheet asking whether to update Guide.txt](macos-26-aarch64-apple-darwin/01-update-archive.png)

| Desktop | Approval | Capture area |
| --- | --- | --- |
| macOS 26.7.2 ARM64 | [AppKit sheet](macos-26-aarch64-apple-darwin/01-update-archive.png) | 1280 × 800 window and sheet |
| Windows Server 2025 x64 | [Win32 TaskDialog](x86_64-pc-windows-msvc/01-update-archive.png) | 485 × 164 native dialog frame |
| Ubuntu 24.04 x64 | [libadwaita dialog](x86_64-unknown-linux-gnu/01-update-archive.png) | 310 × 381 X11 window frame |
| Ubuntu 24.04 ARM64 | [libadwaita dialog](aarch64-unknown-linux-gnu/01-update-archive.png) | 310 × 381 X11 window frame |

**Save As** writes a new archive. The Inspector shows the updated
194-byte `Guide.txt` in the saved copy, with the original archive intact.

![Inspector preview with the last line added in another application](macos-26-aarch64-apple-darwin/02-saved-copy.png)

## Capture provenance

The [#606 capture run](https://github.com/stokaro/arcforge/actions/runs/47727241911)
used merge checkout `c44a8c18f35f72943bd101d23b163fcb344c0237`. Its tree
`11ee20f1a24c7a3f58346c7bb5f4b1aae0612879` matches the PR head `89d7aec8`.
macOS uses Metal with AppKit. Linux uses Glow with Openbox on Xvfb and the
bundled GTK helper. The Linux observer verifies the owned dialog and its
default action, then activates **Update Archive** with Alt+U.

The Windows [x64](https://github.com/stokaro/arcforge/actions/runs/47721566334/job/146310532779)
and [ARM64](https://github.com/stokaro/arcforge/actions/runs/47721566334/job/146310532770)
captures used merge checkout `2b6dee1547cf9eb899e3da0558298dbd41d51bbe` with
tree `94fe0cec503d1445e41467e58c2678ade5c73509`, the tree merged in #604.
The Windows artifact includes the TaskDialog as a native frame and the
archive views as client-area captures.

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/editor-save-back`
in a [supported desktop session](../../docs/native-captures.md). Scenes
109–111 exercise the native editor handoff, the approval dialog, and the
saved ZIP. The harness writes a known edit to the private working copy after
handoff and checks the archive result. On Linux it also checks the bytes
delivered to the process-local fixture editor.

The independent ZIP check compares every member in the source and saved
archives. Only `Documents/Guide.txt` gains `Edited in another app.`. The
source SHA-256 stays the same, all temporary copies owned by the replay are
gone after normal exit, and the unrelated directory is preserved.
