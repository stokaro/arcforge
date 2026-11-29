# Move items between folders

Dragging rows onto a folder row, or onto the archive root, stages a move.
While the drag is held, the target folder row is outlined and a badge next
to the pointer says how many items move. Releasing the button stages the
move as one undo step; the moved row stays selected and its new parent
folder opens. Cut and Paste stage the same move from the keyboard or the
menu.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| README.txt held over the Documents folder, nothing staged yet | [PNG](macos-26-aarch64-apple-darwin/01-drag-onto-folder.png) | [PNG](x86_64-pc-windows-msvc/01-drag-onto-folder.png) | [PNG](x86_64-unknown-linux-gnu/01-drag-onto-folder.png) |
| After the drop: README.txt inside Documents, one staged change | [PNG](macos-26-aarch64-apple-darwin/02-moved-entry.png) | [PNG](x86_64-pc-windows-msvc/02-moved-entry.png) | [PNG](x86_64-unknown-linux-gnu/02-moved-entry.png) |

![Dragging a file onto a folder on macOS 26](macos-26-aarch64-apple-darwin/01-drag-onto-folder.png)

![The moved file inside its new folder on macOS 26](macos-26-aarch64-apple-darwin/02-moved-entry.png)

## Capture details

The [native CI run](https://github.com/stokaro/arcforge/actions/runs/46225925043)
used the PR merge checkout `30bc19ab2698d0c6a577fe1af0a91ff98a1d5b37`. Its
tree, `46cd5d5b1727`, is the tree of PR head
[`655196e5f1ce`](https://github.com/stokaro/arcforge/tree/655196e5f1ce4b395f6515fbede22c112332a7c9).
The capture build uses the production Glow renderer with the
development-only `native-capture` feature. Each image uses light mode at
scale 1.

| Platform | Rendered area | Provenance |
| --- | --- | --- |
| macOS 26.7.2 ARM64 | 1280 × 884 including AppKit titlebar and toolbar | [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | 1024 × 768 client area | [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | 1280 × 800 X11 client area | [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

In the first scene the Documents row carries the drop outline and the
badge reads "Move 1 item"; the status bar shows no staged change. The badge
covers part of the Photos row's date and size while the drag is held, as
any drag image would. In the second scene Documents is expanded, README.txt
is listed and selected inside it, the inspector's Path reads Documents and
the status bar counts one pending change. The Windows and Linux titles start
with `*` and the macOS close button shows the edited dot.

Known differences: the status bar names the staged move "1 pending rename",
because a move is stored as a new path for each entry; it should say
"move". The New Folder change renames the count to "1 pending rename or
move"; these images predate it. In the 1024-pixel-wide Windows window the
contents table clips the Kind column, a layout that predates this change.

## Reproduce

The harness opens the generated `workspace-demo.zip`, presses the primary
button on the README.txt row, moves the pointer onto the Documents row in
four steps and saves the first image once that row reports the dragged
payload. It then releases the button there, moves the pointer off the rows
so no tooltip covers the result, and saves the second image once the move is
staged and the moved row is listed. The fixture is unchanged after the
capture.

Run `cargo xtask gui-capture --directory target/native-gui/move` in a
[supported desktop session](../../docs/native-captures.md) to repeat the
capture. Scenes 32 and 33 of the full sequence produce these images. Since
#154 the folder opens under the held drag before scene 32 is captured; the
[drag targets gallery](../zip-drag-targets/README.md) has those images.
