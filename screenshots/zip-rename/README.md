# Rename in a ZIP archive

See the native candidate and cancellation replays on
[macOS](macos-26-ime/README.md) and [Linux X11 with Mozc](x11-mozc/README.md).
The [GNOME](gnome-wayland-dead-keys/README.md) and
[Plasma](plasma-wayland-dead-keys/README.md) Wayland replays cover accent
composition in archive search and inline rename. A separate [macOS dead-key replay](macos-26-dead-keys/README.md)
checks the same actions with the U.S. input source.

Choose **Rename…** from the row's context menu. The inline editor selects the
name stem and keeps the extension visible. Press Return to apply the rename
or Escape to cancel. After applying, the row stays selected, the inspector
shows the new name, and the status bar reports one pending rename.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| Inline editor selects `Guide` in `Guide.txt` | [PNG](macos-26-aarch64-apple-darwin/01-inline-rename.png) | [PNG](x86_64-pc-windows-msvc/01-inline-rename.png) | [PNG](x86_64-unknown-linux-gnu/01-inline-rename.png) |
| Staged `Handbook.txt` stays selected | [PNG](macos-26-aarch64-apple-darwin/02-staged-rename.png) | [PNG](x86_64-pc-windows-msvc/02-staged-rename.png) | [PNG](x86_64-unknown-linux-gnu/02-staged-rename.png) |

![Inline ZIP rename on macOS 26](macos-26-aarch64-apple-darwin/01-inline-rename.png)

## Capture details

The [native CI run](https://github.com/stokaro/arcforge/actions/runs/46156595853)
used the clean checkout `f951e56ada0cb39e2426ca4e9c366d8c79709719`, with the
same content tree as [the implementation commit](https://github.com/stokaro/arcforge/tree/6732f7e685431a01099db18d6be80f554195456b).
The capture build uses the production Glow renderer with the development-only
`native-capture` feature. Each image uses light mode at scale 1.

| Platform | Rendered area | Provenance |
| --- | --- | --- |
| macOS 26 ARM64 | 1280 × 884 including AppKit titlebar and toolbar | [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | 1024 × 768 client area | [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | 1280 × 800 X11 client area | [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

The editor, filename and inspector are readable in all six images. The
macOS titlebar shows the document's edited state after applying the rename.
The macOS Modified column clips the timestamp edge, and the Windows Kind column
clips cell text at this width. Toolbar, column and typography differences
are recorded in the [reference inventory](../../docs/reference/betterzip-6.md).

## Reproduce

Generate the fixture with
`python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`. Open the
archive, expand Documents and right-click Guide.txt. Choose **Rename…**, type
`Handbook` over the selected stem, then press Return. Use **Save As** and open
the resulting ZIP to see the renamed entry. The keyboard shortcut to start
renaming is Return on macOS and F2 on Windows and Linux.

Run `cargo xtask gui-capture --directory target/native-gui/rename-review` in a
[supported desktop session](../../docs/native-captures.md) to repeat the
capture. The harness sends text and Enter to the focused editor. It opens the
staged name, stages deletion of `Photos/Color-study.png`, and saves another
ZIP. Python `zipfile` independently confirms that the saved archive has the
expected filenames, the same bytes for every retained entry, and the same
archive comment.
