# Packed totals after staging disk files

These are unaltered desktop captures of ArcForge commit `6b444ab26e410afc1223d487379b6f82b5194a50`, built with the pinned Rust toolchain using `cargo build --locked --target <target> -p arcforge`. The Linux build also includes `arcforge-alert-gtk`. The workspaces use the light appearance at 100% app zoom.

On macOS, open the synthetic `Archive.zip`, select `Scope`, then use **Add Files** to choose `New.txt` and **Stage Changes**. The selected folder shows **37 bytes** for Size and **After Save** for Compressed. At this window width, **Ratio** is to the right of the visible table.

On Windows and GNOME, open the synthetic `Disk update.zip`, expand and select `Scope`, then choose **File → Update from Disk → Synchronize folder**. The disk folder replaces `Match.txt`, adds `New.txt`, and omits `Stale.txt`. Choose **Stage Changes**. The staged rows and their parent show dashes in **Ratio**. The selected folder shows **39 bytes** for Size and **After Save** for Compressed. The unaffected `Keep.txt` still shows a ratio of 100%.

| Desktop | Scenes | Capture and verification |
|---|---|---|
| macOS 26.7.2, ARM64 | [Staged folder](macos-26-arm64/01-staged-folder.png) | Composed region including AppKit window chrome, 940 × 660 points and pixels at 1×. The replay verifies the visible **After Save** value and the unchanged source bytes. [Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47497614585/job/145604168827) |
| Windows 11 build 26200, ARM64 | [Staged folder](windows-11-arm64/01-staged-folder.png), [saved copy](windows-11-arm64/02-saved-copy.png) | Native DWM frame with window chrome, 982 × 611 pixels at 96 DPI, 980 × 610 client. The replay verifies Undo and Redo and reopens the Save As copy. An independent ZIP reader verifies the three expected payloads and their CRCs. The source stays byte-identical. [Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47497170735/job/145602765495) |
| GNOME Shell 46, Ubuntu 24.04.5 ARM64 | [Staged folder](gnome-wayland/01-staged-folder.png) | Unaltered 1600 × 1000 screenshot of the nested Wayland desktop including the window chrome. The workspace is configured at 1060 × 720 logical pixels with 1× desktop scale. The replay recognizes the Compressed row, checks Undo and Redo, and independently verifies the Save As payloads and CRCs. The source stays byte-identical. [Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47497614585/job/145604168627) |

The [Windows replay workflow](https://github.com/stokaro/arcforge/blob/067ed53f830d331a285c84b1821b05b965c4e99d/.github/workflows/pending-packed-native.yml) and [macOS and GNOME replay workflow](https://github.com/stokaro/arcforge/blob/62cc531fccc304b635fbc74d0df3ce74b6cf460a/.github/workflows/pending-packed-native.yml) contain the fixture definitions and desktop input sequences. The captures cover one light, normal-zoom workflow per desktop.
