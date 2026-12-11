# Archive opening progress

While an archive opens, the workspace and the status bar name the current
phase with its own counter, and **Stop** stays available. The
[open-progress contract](../../docs/decisions/open-progress.md) defines the
phases, when a percentage is shown, and cancellation.

| Scene | Status text | macOS | Windows | Linux |
| --- | --- | --- | --- | --- |
| 105, a search for the archive header in `Field Notes Setup.exe` (3 MiB) | `Looking for the archive… 64.0 KiB of 3.0 MiB (2%)` | [Native window](aarch64-apple-darwin/105-archive-search-status.png) | [Application client](x86_64-pc-windows-msvc/105-archive-search-status.png) | [Application client](x86_64-unknown-linux-gnu/105-archive-search-status.png) |
| 106, the list of `Large listing.zip` (40,000 entries) | `Preparing the list… 1024 of 40000 entries (2%)` | [Native window](aarch64-apple-darwin/106-list-preparation.png) | [Application client](x86_64-pc-windows-msvc/106-list-preparation.png) | [Application client](x86_64-unknown-linux-gnu/106-list-preparation.png) |
| 118, a compressed TAR that ArcForge decodes to read its entries | `Reading archive metadata… 448.0 KiB of 7.7 MiB (5%) · 1.0 MiB decoded` | [Native window](aarch64-apple-darwin/118-decoded-open-status.png) | [Application client](x86_64-pc-windows-msvc/118-decoded-open-status.png) | [Application client](x86_64-unknown-linux-gnu/118-decoded-open-status.png) |

The harness pauses the open at a fixed report, so the same running phase is
visible on each desktop. The observer acknowledges the frame, and the driver
checks that the fixture keeps its bytes. In scene 118 the pause is at 1 MiB of
decoded data. The amount read from the file by then depends on the read size,
so the Windows frame shows `384.0 KiB of 7.7 MiB (4%)`.

The scenes record the visible progress and the Stop control. Tests cover the
timing and the cancellation of each phase.

## Reproduction and provenance

`cargo xtask gui-capture --target <target> --directory <new-directory>`
reproduces the scenes.

[CI run 48729536940](https://github.com/stokaro/arcforge/actions/runs/48729536940)
built the clean merge commit `39715a39255a03cfd6ee3517607a764350609606` of
source commit `a424f5a8`. The PNG files match its artifacts byte for byte.
The macOS files show the whole window with its AppKit toolbar, the others the
client area. All use the light appearance at 1× app zoom and 1× native scale.

| Desktop | Size | Source artifact |
| --- | --- | --- |
| macOS 26.7.2 (25G332) ARM64, Metal | 1280 × 800 | [macOS capture](https://github.com/stokaro/arcforge/actions/runs/48729536940/artifacts/16495860046) |
| Windows Server 2025 x64, 96 DPI | 960 × 640 | [Windows capture](https://github.com/stokaro/arcforge/actions/runs/48729536940/artifacts/16495818124) |
| Ubuntu 24.04 x64, Xvfb X11 | 1280 × 800 | [Linux capture](https://github.com/stokaro/arcforge/actions/runs/48729536940/artifacts/16495497523) |
