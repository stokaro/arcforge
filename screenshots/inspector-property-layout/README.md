# Inspector property layout

Choosing a file, an inferred folder or a staged item in the tabbed Inspector
keeps property labels aligned on the left and values on the right. The file
preview stays above the card. Folder and staged-item explanations sit below it.
[Design decision](../../docs/reference/betterzip-6.md#windows-and-linux-desktop-controls--2026-12-02)

## Native macOS and Windows

The [native capture run](https://github.com/stokaro/arcforge/actions/runs/47134188060)
used clean merge checkout `be55e87e79850aca1e74dbb23c0de24cae4e9aea`. Its tree
`684316870a310090e9b2113db7c914ab365d0727` matches the code commit
[`287fdbf`](https://github.com/stokaro/arcforge/commit/287fdbfa8199445d25e93b595bd4939aa2e70db4).
The capture build uses the production Glow backend and the development-only
`native-capture` feature. Both sessions use light appearance at scale 1.

| State | macOS 26.7.2 ARM64, 1280 × 800 AppKit window | Windows Server 2025 x64 build 26100.33828, 960 × 671 client area |
| --- | --- | --- |
| New folder selected and its name editor open | [Scene 34](macos-26-arm64/34-new-folder-native-window.png) | [Scene 34](windows-server-2025-x64/34-new-folder.png) |
| Staged copy selected with its source note | [Scene 37](macos-26-arm64/37-staged-copies-native-window.png) | [Scene 37](windows-server-2025-x64/37-staged-copies.png) |

Run `cargo xtask gui-capture --directory /path/to/inspector-capture` in a
[supported session](../../docs/native-captures.md). The harness produces the
original `workspace-demo.zip` with `scripts/generate_ui_fixture.py --images`,
stages New Folder under `Documents` in scene 34, and stages Copy and Paste of the
moved `Documents/README.txt` in scene 37. The fixture stays byte-identical.
[macOS artifact](https://github.com/stokaro/arcforge/actions/runs/47134188060/artifacts/15740131358) ·
[Windows artifact](https://github.com/stokaro/arcforge/actions/runs/47134188060/artifacts/15739724566)

The macOS property card retains its existing alignment and spacing. The
composed frames include the AppKit toolbar and inactive window controls. The
Windows frames show the command strip and selected rows. At the capture width,
the copy name is shortened in the archive table and visible in full in the
Inspector. The Windows frames exclude the outer system window controls.

## GNOME and Plasma Wayland ARM64

The sessions used the ordinary binary from the same source, built with
`CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`. GNOME Shell 46.0
and Mutter 46.2 ran on Ubuntu 24.04.5. Plasma Shell and KWin 6.3.6 ran on
Debian 13.8 nested in Weston 14.0.2. The 900 × 700 ArcForge client used light
appearance at 1×. Both compositor sessions had a 1440 × 900 output within
a 1600 × 1000 Xvfb desktop at 96 DPI. The original frames include the
composed desktop and window decoration.

| State | GNOME Shell | Plasma |
| --- | --- | --- |
| Inferred `Shelf` folder, totals and extraction note | [Frame](gnome-wayland-arm64/01-inferred-folder.png) | [Frame](plasma-wayland-arm64/01-inferred-folder.png) |
| Saved `Readme.txt` with its real preview | [Frame](gnome-wayland-arm64/02-saved-file.png) | [Frame](plasma-wayland-arm64/02-saved-file.png) |
| `Readme (copy).txt`, selected after Paste, with its source note | [Frame](gnome-wayland-arm64/03-staged-copy.png) | [Frame](plasma-wayland-arm64/03-staged-copy.png) |

Create `Inspector.zip` from three Stored members named `Readme.txt`,
`Shelf/Guide.txt` and `Shelf/Branch/Notes.txt`, each containing the text
`ArcForge Inspector sample.` and a newline. Click `Shelf`, then click
`Readme.txt`. Press Ctrl+C and Ctrl+V. The replays checked the selected
row through AT-SPI and the visible Inspector text before capturing. Both
copies stayed staged and the source archive stayed byte-identical.
[GNOME replay](gnome-wayland-arm64/replay.json) · [GNOME package versions](gnome-wayland-arm64/versions.txt) ·
[Plasma replay](plasma-wayland-arm64/replay.json) · [Plasma package versions](plasma-wayland-arm64/versions.txt)

The tabs, heading, property labels and staging notes remain readable at the
tested compact width. The archive table still requires horizontal scrolling
to reach trailing columns. The dedicated inferred-folder desktop replay
covers Linux Wayland. The Windows and macOS frames show the staged-folder
and staged-copy cases. Dark appearance and higher display scales are outside
this capture set.
