# Archive opening progress

When opening a file with data before the archive header, ArcForge reports
**Looking for the archive…** with the amount read. The empty workspace shows
the search stage, and the status bar keeps **Stop** available.

| Platform | Scene 105 | Size |
| --- | --- | --- |
| macOS 26 ARM64 | [AppKit workspace](aarch64-apple-darwin/105-archive-search-status.png) | 1280 × 800 |
| Windows Server 2025 x64 | [Application client](x86_64-pc-windows-msvc/105-archive-search-status.png) | 960 × 640 |
| Ubuntu 24.04 X11 x64 | [Application client](x86_64-unknown-linux-gnu/105-archive-search-status.png) | 1280 × 800 |

The harness pauses the synthetic 3 MiB `Field Notes Setup.exe` search at
64.0 KiB so the same running stage is visible on each desktop. The observer
acknowledges the frame and the driver checks that the fixture keeps its bytes.
This scene records the visible progress and Stop control. The
[open-progress contract](../../docs/decisions/open-progress.md) documents
stage timing and cancellation.

Reproduce the scene through
`cargo xtask gui-capture --target <target> --directory <new-directory>`.
The [source snapshot, original artifacts, and display settings](../macos-archive-metadata/README.md#reproduction-and-provenance)
are shared with the metadata scenes from the same run. Each platform's
evidence record includes the original PNG digest and the observed status.
