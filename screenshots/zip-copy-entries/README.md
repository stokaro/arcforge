# Copy items inside the archive

Copy and Paste of `Documents/README.txt` into `Documents`, the folder that
holds it. The staged copy takes the platform file manager's copy name, becomes
the selection, and carries a green plus at its icon until the save. The
inspector names the original. The new folder from the earlier scene keeps its
plus too.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| The selected copy with its marker and the inspector's note | [PNG](macos-26-aarch64-apple-darwin/01-staged-copy-marked.png) | [PNG](x86_64-pc-windows-msvc/01-staged-copy-marked.png) | [PNG](x86_64-unknown-linux-gnu/01-staged-copy-marked.png) |

![The staged copy on macOS 26](macos-26-aarch64-apple-darwin/01-staged-copy-marked.png)

## Capture details

The images came from
[native CI run 46256034306](https://github.com/stokaro/arcforge/actions/runs/46256034306),
which built the PR #169 merge checkout `3c4585b46c7ab4cb972e2597ec57e3efa98174b1`.
Its tree, `061feb8770b6`, is the tree of PR head
[`6a7bc6b69a92`](https://github.com/stokaro/arcforge/tree/6a7bc6b69a920cd9e9882c4da67d02e28f2fe3a4)
and of the later head that merged `main` after #170 without changing files.
The capture build uses the production Glow renderer with the
development-only `native-capture` feature. Each image uses light mode at
scale 1.

| Platform | Rendered area | Copy name | Provenance |
| --- | --- | --- | --- |
| macOS 26.7.2 ARM64 | 1280 × 884 including AppKit titlebar and toolbar | README copy.txt | [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | 1024 × 768 client area | README - Copy.txt | [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | 1280 × 800 X11 client area | README (copy).txt | [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

The scene continues from the extraction scenes (35 and 36), which follow the
staged move and New Folder, so the status bar still counts one move and one
new folder. The capture closes the extraction sheet, opens Documents, selects
the moved README, chooses Copy, selects Documents and chooses Paste. The
validator requires exactly one staged copy at the platform's copy name, and
requires it to be selected, drawn with the marker, and the document to be
marked as edited.

Known differences: these captures predate the native type sizes of #174, so
text is 14 points and the Modified column cuts the time on macOS.
The moved README has no marker yet; #174 adds markers for moved and renamed
rows. The Windows window is narrower, so the Kind column is cut.

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/copy-entries` in a
[supported desktop session](../../docs/native-captures.md) to repeat the
capture. Scene 37 of the full sequence produces these images.
