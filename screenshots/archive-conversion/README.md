# Archive conversion review

File > Convert Archive opens a native review before writing a new archive.
The synthetic source ZIP has a comment. The review names the PAX TAR
output, discloses the loss of comments, and offers Review Entries.
Cancel is the default.

| Platform | Native window | Capture |
| --- | --- | --- |
| macOS 26.7.2 ARM64, 1× light | [AppKit sheet](macos-26-aarch64-apple-darwin/01-review.png) | [Scene 119](https://github.com/stokaro/arcforge/actions/runs/48992403731/artifacts/16625470360) |
| Windows Server 2025 x64, 100% light | [Task dialog](x86_64-pc-windows-msvc/01-review.png) | [Scene 119](https://github.com/stokaro/arcforge/actions/runs/48992403731/artifacts/16626150631) |
| Ubuntu 24.04 x64 with Openbox on X11, 1× light | [GTK dialog](x86_64-unknown-linux-gnu/01-review.png) | [Scene 119](https://github.com/stokaro/arcforge/actions/runs/48992403731/artifacts/16624914909) |

The images are unmodified. [Provenance](capture-provenance.json) records the
shared source tree, fixture, and pixel digests. The native observers checked
ownership and dismissed the review with Escape on macOS, the native Cancel
button on Windows, and a window-manager close on Linux. Each run verified
that the ZIP was unchanged and that no conversion output appeared. The
[Linux ARM64 replay](https://github.com/stokaro/arcforge/actions/runs/48992403731/artifacts/16625704006)
verified the same X11 behavior. Windows elides the middle of the long hosted
path. The output filename and loss disclosure remain visible.

Reproduce with `cargo xtask gui-capture --target TARGET --directory NEW_DIRECTORY`
in the matching native session and inspect `119-archive-conversion-review`.
The [native capture contract](../../docs/native-captures.md#archive-conversion-review)
describes which steps the scene observes.
