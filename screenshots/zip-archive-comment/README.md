# Edit the archive comment

With no entry selected, the inspector shows **Archive Info** and a
**Comment** editor below the archive totals. Typing marks the document as
changed; **Save** writes the comment with the next saved archive, and
**Cancel** returns to the stored text. The draft follows the normal document
rules: Close, Quit and opening another archive ask before dropping it.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| Comment typed, Cancel and Save visible, nothing selected | [PNG](macos-26-aarch64-apple-darwin/01-archive-comment.png) | [PNG](x86_64-pc-windows-msvc/01-archive-comment.png) | [PNG](x86_64-unknown-linux-gnu/01-archive-comment.png) |

![The archive comment editor on macOS 26](macos-26-aarch64-apple-darwin/01-archive-comment.png)

## Capture details

The [native CI run](https://github.com/stokaro/arcforge/actions/runs/46221553695)
used the PR merge checkout `fe83ed9acffd9450220d42fac8fa63b8b54a6ca8`. Its
tree, `49bf03956763`, is the tree of PR head
[`ebf56b92178a`](https://github.com/stokaro/arcforge/tree/ebf56b92178aa7097885243db44cf03c452abf32).
The capture build uses the production Glow renderer with the
development-only `native-capture` feature. Each image uses light mode at
scale 1.

| Platform | Rendered area | Provenance |
| --- | --- | --- |
| macOS 26.7.2 ARM64 | 1280 × 884 including AppKit titlebar and toolbar | [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | 1024 × 768 client area | [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | 1280 × 800 X11 client area | [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

The two-line draft, the Cancel and Save buttons and the archive totals are
readable in all three images. The window titles on Windows and Linux start
with `*`, because an unsaved comment draft counts as a change; the staged-edit
state itself is clean. On macOS the close button shows the edited dot for the
same reason. The editor scrolls Cancel and Save into view, so in the
768-pixel-high Windows window the top of Archive Info (the title and the
Entries row) is scrolled out of the inspector. In the same narrow window the
contents table clips the Kind column; that layout predates this change.

## Reproduce

The harness opens the generated `workspace-demo.zip`, clears the selection
and puts the draft `Spring release` / `Built from the workspace demo
sources.` into the editor's state; it does not send key presses. Readiness waits until the editor has scrolled its
buttons into view and one more frame has been drawn. The fixture is
unchanged after the capture.

Run `cargo xtask gui-capture --directory target/native-gui/comment` in a
[supported desktop session](../../docs/native-captures.md) to repeat the
capture. Scene 31 of the full sequence produces these images.
