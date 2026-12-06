# Pinned folders in Files

Open a synthetic `FilesDemo.zip`, expand Documents, and pin the Atlas and
Birch subfolders using **Pin Folder to Sidebar** from their context menus.
Collapse Documents so the pinned copies are visible on their own. Select
Birch and use the Files footer to move it up, down, and up again. Restart
and check that Birch appears above Atlas. Unpin Birch, restart again, and
check that only Atlas appears as a pin.

Each replay compared the visible order with the order in a disposable
settings file and decoded the stored native paths back to the original
folders. Both folders and their marker files remained on disk. The ZIP
kept its original bytes. Windows used one plain-text entry in the ZIP.
GNOME and Plasma used two.

All three replays built clean ArcForge source
`d691e4201b51f6e87e67e63b63bcdb638887fec3` with Rust 1.100.1 and
`cargo build --locked --target TARGET -p arcforge`. Captures are unaltered and
show light appearance at 1×. The Mac baseline for this behavior is recorded
separately. [Desktop parity matrix](../../.research/skills/arcforge-native-ui-ux/references/parity-matrix.md)

| Desktop | Pinned | Reordered | After restart | Unpinned | Replay |
| --- | --- | --- | --- | --- | --- |
| Windows Server 2025 x64 | [Atlas and Birch](windows-server-2025-x64/01-pinned.png) | [Birch above Atlas](windows-server-2025-x64/02-reordered.png) | [Restored order](windows-server-2025-x64/03-after-relaunch.png) | [Atlas remains](windows-server-2025-x64/04-unpinned.png) | [Checks](windows-server-2025-x64/replay.json) |
| GNOME Wayland ARM64 | [Atlas and Birch](gnome-wayland-arm64/01-pinned.png) | [Birch above Atlas](gnome-wayland-arm64/02-reordered.png) | [Restored order](gnome-wayland-arm64/03-after-relaunch.png) | [Atlas remains](gnome-wayland-arm64/04-unpinned.png) | [Checks](gnome-wayland-arm64/replay.json) |
| Plasma Wayland x64 | [Atlas and Birch](plasma-wayland-x64/01-pinned.png) | [Birch above Atlas](plasma-wayland-x64/02-reordered.png) | [Restored order](plasma-wayland-x64/03-after-relaunch.png) | [Atlas remains](plasma-wayland-x64/04-unpinned.png) | [Checks](plasma-wayland-x64/replay.json) |

## Windows Server 2025

Build 26100 at 96 DPI, native DWM window captures at 902 × 601 pixels. UI
Automation located the real Files rows and the footer buttons. Mouse input
opened the [Win32 Pin menu](windows-server-2025-x64/pin-Atlas.png) and
chose the command. The driver closed the real main window and relaunched
the app with the same profile. The restart frame includes the tooltip
for Move Location Up. The replay record also names `pin-Birch.png`, the
menu opened on Birch; it is byte for byte the same as the Atlas menu, so only
that one is kept here. The run's artifact keeps both and a state record for
each stage. [Windows run](https://github.com/stokaro/arcforge/actions/runs/47553589524)

## GNOME and Plasma

GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04 ARM64. The 1600 × 1000 PNGs
show the nested 1440 × 900 GNOME display and the composed window controls.
Plasma and KWin 6.6.7 on Ubuntu 26.04.1 x64 run in a nested 1440 × 900
Wayland desktop with Breeze window controls in the original frames. XTEST sent the context clicks to each
nested compositor and AT-SPI invoked the rendered desktop actions. The app
was stopped with SIGTERM after each settings write was confirmed. The next
process loaded the same profile and restored the expected order.
[GNOME run](https://github.com/stokaro/arcforge/actions/runs/47555615403) ·
[Plasma run](https://github.com/stokaro/arcforge/actions/runs/47555615428)

## Status text in the Pinned frames

In the GNOME and Plasma Pinned frames, the new Birch row's status reads
"Checkin": "Checking…" is cut off at the pane's right edge, while row names
fade there. This was [#555](https://github.com/stokaro/arcforge/issues/555),
fixed by [#557](https://github.com/stokaro/arcforge/pull/557) after these
captures were taken; its own gallery shows the fixed status. The order checks
are not affected.
