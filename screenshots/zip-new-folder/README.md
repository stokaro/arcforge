# New Folder

New Folder stages an empty folder inside the selected folder. The new row
is selected and its name editor opens with the platform file manager's
default name, so typing a name and pressing Return names it. The inspector
says the folder is not saved yet; Save writes it as an explicit directory
record.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| New Folder inside Documents, name editor open with the default name | [PNG](macos-26-aarch64-apple-darwin/01-new-folder-name-editor.png) | [PNG](x86_64-pc-windows-msvc/01-new-folder-name-editor.png) | [PNG](x86_64-unknown-linux-gnu/01-new-folder-name-editor.png) |

![A new folder with its name editor open on macOS 26](macos-26-aarch64-apple-darwin/01-new-folder-name-editor.png)

## Capture details

The [native CI run](https://github.com/stokaro/arcforge/actions/runs/46229767093)
used the PR merge checkout `d99260f3f6ce78dd1914c16bd83f1a049b3c9b41`. Its
tree, `091c7cb91f32`, is the tree of PR head
[`81f1b57747c5`](https://github.com/stokaro/arcforge/tree/81f1b57747c5308c38a7b934146d03c7caf75141).
The capture build uses the production Glow renderer with the
development-only `native-capture` feature. Each image uses light mode at
scale 1.

| Platform | Rendered area | Default name | Provenance |
| --- | --- | --- | --- |
| macOS 26.7.2 ARM64 | 1280 × 884 including AppKit titlebar and toolbar | untitled folder | [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | 1024 × 768 client area | New folder | [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | 1280 × 800 X11 client area | Untitled Folder | [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

The scene continues from the staged move of README.txt into Documents
(scene 33), so the status bar counts "1 pending rename or move" and "1
pending new folder". The new row sits in Documents in name order, with "—"
for its modification time, which Save sets. The name editor holds the
selected default name. The inspector shows the parent path, zero items and
"Not saved yet. Save adds this folder to the archive." The Windows and Linux
titles start with `*` and the macOS close button shows the edited dot. The
macOS toolbar shows the New Folder button next to Delete; the narrower
Windows window moves it into the overflow menu.

Known differences: the empty new folder shows a disclosure triangle, as
Finder's list view does for empty folders. In the 1024-pixel-wide Windows
window the contents table clips the Kind column, a layout that predates this
change.

## Reproduce

The harness opens the generated `workspace-demo.zip`, stages the move from
scene 33, selects the Documents folder and dispatches New Folder. It saves
the image once the new row is drawn with a focused name editor, and its
validator checks the platform default name, the folder path and the staged
counts. The fixture is unchanged after the capture.

Run `cargo xtask gui-capture --directory target/native-gui/new-folder` in a
[supported desktop session](../../docs/native-captures.md) to repeat the
capture. Scene 34 of the full sequence produces these images.
