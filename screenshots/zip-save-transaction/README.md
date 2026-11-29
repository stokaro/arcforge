# Save a ZIP archive in place

Stage a change and choose **Save** on the toolbar or in the File menu
(Command-S on macOS, Ctrl+S on Windows and Linux). ArcForge writes and
verifies a new archive, then replaces the opened file in one rename. The
workspace reopens the saved archive with a clean undo history, and the status
bar names the saved change.

If another application rewrites the archive while edits are staged, Save
refuses to overwrite it. The edits stay staged, Save and Save As are disabled,
and the status bar offers **Reopen**.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| Saved in place: `Photos/Color-study.png` removed, document clean | [PNG](macos-26-aarch64-apple-darwin/01-saved-in-place.png) | [PNG](x86_64-pc-windows-msvc/01-saved-in-place.png) | [PNG](x86_64-unknown-linux-gnu/01-saved-in-place.png) |
| Source changed on disk: deletion still staged, Reopen offered | [PNG](macos-26-aarch64-apple-darwin/02-source-changed.png) | [PNG](x86_64-pc-windows-msvc/02-source-changed.png) | [PNG](x86_64-unknown-linux-gnu/02-source-changed.png) |

![Source conflict on macOS 26](macos-26-aarch64-apple-darwin/02-source-changed.png)

## Capture details

The [native CI run](https://github.com/stokaro/arcforge/actions/runs/46212255891)
used the PR merge checkout `78cc20dccae81560b88c879a4272dce74dffcd0c`, built
from [the implementation commit](https://github.com/stokaro/arcforge/commit/0543122f1db524cd045044888227c3d24b52cd36)
on top of `main`. The capture build uses the production Glow renderer with the
development-only `native-capture` feature. Each image uses light mode at
scale 1.

| Platform | Rendered area | Provenance |
| --- | --- | --- |
| macOS 26 ARM64 | 1280 × 884 including AppKit titlebar and toolbar | [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | 1024 × 768 client area | [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | 1280 × 800 X11 client area | [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

The status line, the Reopen button and the pending-deletion count are
readable in all six images. On macOS the close button shows the document's
edited state in the conflict scene and the clean state after the save. The
portable toolbar on Windows and Linux shows Save disabled in both scenes,
because the saved document is clean and the conflicting one cannot be saved.
The emptied `Photos` folder stays visible as a 0-byte implicit folder. Toolbar,
column and typography differences are recorded in the
[reference inventory](../../docs/reference/betterzip-6.md).

## Reproduce

The harness copies the generated `workspace-demo.zip` to `workspace-save.zip`,
opens the copy, deletes `Photos/Color-study.png` and dispatches Save. Python
`zipfile` then checks that the replaced file lists every original entry except
the deleted one, keeps the archive comment, passes CRC checks and has the same
bytes for each retained entry. No `.arcforge-save-*` staging directory may
remain.

For the conflict scene the harness stages deletion of `Documents/Guide.txt`,
overwrites `workspace-save.zip` with the original demo archive to stand in for
another application, and dispatches Save again. The check confirms that the
file still holds exactly those external bytes.

Run `cargo xtask gui-capture --directory target/native-gui/save-review` in a
[supported desktop session](../../docs/native-captures.md) to repeat the
capture. Scenes 29 and 30 of the full sequence produce these images.
