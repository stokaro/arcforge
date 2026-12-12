# Archive conversion review

File > Convert Archive opens a native review before writing a new archive.
The synthetic source ZIP has a comment. The review names the PAX TAR
destination, discloses the loss of comments, and offers Review Entries.
Cancel is the default.

| Platform | Native window | Capture |
| --- | --- | --- |
| macOS 26.7.3 ARM64, 1× light | [AppKit sheet](macos-26-aarch64-apple-darwin/01-review.png) | [Scene 119](https://github.com/stokaro/arcforge/actions/runs/48985627671/artifacts/16622101771) |

The image is unmodified. [Provenance](capture-provenance.json) records its
source tree, fixture and pixel digest. The observer dismissed the owned
sheet with Escape and verified that the ZIP was unchanged and that no
conversion output appeared.

Reproduce with `cargo xtask gui-capture --target TARGET --directory NEW_DIRECTORY`
in the matching native session and inspect `119-archive-conversion-review`.
The [native capture contract](../../docs/native-captures.md#archive-conversion-review)
describes which steps the scene observes. Windows and Linux captures are
pending.
