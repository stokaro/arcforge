# Drop targets while dragging inside an archive

A drag inside the archive can end on any row of the outline. A file row stands
for the folder that holds it, the empty space below the list for the open
folder, and a collapsed folder opens when the pointer rests on it. The destination folder
and its visible rows are outlined as one group, the way Finder marks a drop
into a list. The list does not draw an insertion line, because its rows are
sorted by column and have no manual order.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| README.txt held over the collapsed Documents folder, which opened with its rows outlined and the badge "Move 1 item" | [PNG](macos-26-aarch64-apple-darwin/01-folder-opened-under-drag.png) | [PNG](x86_64-pc-windows-msvc/01-folder-opened-under-drag.png) | [PNG](x86_64-unknown-linux-gnu/01-folder-opened-under-drag.png) |
| After the release, README.txt selected inside Documents and one staged move counted | [PNG](macos-26-aarch64-apple-darwin/02-moved-into-opened-folder.png) | [PNG](x86_64-pc-windows-msvc/02-moved-into-opened-folder.png) | [PNG](x86_64-unknown-linux-gnu/02-moved-into-opened-folder.png) |

![The opened folder under a held drag on macOS 26](macos-26-aarch64-apple-darwin/01-folder-opened-under-drag.png)

## Capture details

The [native CI run](https://github.com/stokaro/arcforge/actions/runs/46237219886)
used the PR merge checkout `8a03ad3c9575db238820a23960b39e2d0ed00ee5`. Its
tree, `9b6564d9a6a6`, is the tree of PR head
[`47867beec2a7`](https://github.com/stokaro/arcforge/tree/47867beec2a770a366928a600de7c7f4b134044e)
and of the squash merge `fb49259` on main.
The capture build uses the production Glow renderer with the
development-only `native-capture` feature. Each image uses light mode at
scale 1.

| Platform | Rendered area | Provenance |
| --- | --- | --- |
| macOS 26.7.2 ARM64 | 1280 × 884 including AppKit titlebar and toolbar | [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | 1024 × 768 client area | [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | 1280 × 800 X11 client area | [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

The harness sends real pointer events: it presses on README.txt at the
archive root, moves onto the collapsed Documents row and rests there until
the folder opens. The validator for the first image requires one dragged
row, Documents as the target, the folder expanded and exactly Documents and
its three visible rows in the outlined group, with nothing staged yet. The second image is taken
after the button is released; the validator requires the moved entry
`Documents/README.txt` and the staged move. On macOS the title shows
"Edited", and on Windows and Linux the window title starts with `*`.

Known differences: the narrower Windows window hides the Ratio column and
part of the toolbar behind the overflow button.

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/drag-targets` in
a [supported desktop session](../../docs/native-captures.md) to repeat the
capture. Scenes 32 and 33 of the full sequence produce these images.
