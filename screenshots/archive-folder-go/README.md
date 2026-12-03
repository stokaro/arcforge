# Archive folder commands in Go

[Issue #146](https://github.com/stokaro/arcforge/issues/146) tracks command
reachability. [Issue #334](https://github.com/stokaro/arcforge/issues/334)
tracks desktop parity. This replay covers opening a selected archive folder
and going to the parent of the current location. Both actions enter the
same history as the existing breadcrumb and double-click navigation.

The application source is [`74e29f0`](https://github.com/stokaro/arcforge/commit/74e29f0bfdbb990434413eee5fd143b117fe0404).
Use Rust 1.100.1, the locked workspace, and a fresh portable profile in
light appearance. Create `Folders.zip` with stored `Root.txt`,
`Shelf/Child.txt`, and `Shelf/Branch/Leaf.txt` entries. Use the default Outline
view. The marker names distinguish the root, folder, and nested folder in
composed windows. The [capture workflow](https://github.com/stokaro/arcforge/actions/runs/47124779555)
builds that source and exercises the installed menu and platform key events.

| State | Expected result |
| --- | --- |
| Archive root, no selection | Open Folder and Enclosing Folder are disabled |
| One folder selected | Open Folder is enabled, and folder contents replace the root rows |
| Nested folder | Enclosing Folder moves up exactly one level |
| Back after ascending | The previous folder returns through the existing history |
| Search focused or a selected folder hidden by a collapsed ancestor | Shared regression checks cover keyboard focus, the menu route from Search, and a disabled Open Folder for a hidden row |

## macOS 26 ARM64

macOS 26.7.2, light appearance. The AppKit window measures 1024 × 674
points and pixels at 1×. The captures include window chrome and exclude the
system menu bar. Accessibility verified item availability and invoked both
menu commands. CGEvent verified Command+Down and Command+Up separately.
Build with `cargo build --locked -p arcforge` and `CARGO_PROFILE_DEV_DEBUG=0`.
The narrow Outline shows the file kind edge, with the navigation path visible
above and below the table.

[Start at root](macos-arm64/01-archive-root.png) ·
[Command+Down](macos-arm64/02-command-down-opened-folder.png) ·
[Open Folder menu command](macos-arm64/03-appkit-menu-opened-nested-folder.png) ·
[Command+Up](macos-arm64/04-command-up-ascended-one-level.png) ·
[Enclosing Folder menu command](macos-arm64/05-appkit-menu-ascended-to-root.png) ·
[Replay report](macos-arm64/replay.json)

## Windows Server 2025 x64

Light appearance at 96 DPI, with the system caption and real Go pop-up in a
946 × 652 composed window. Build with
`cargo build --locked --target x86_64-pc-windows-msvc -p arcforge` and
`CARGO_PROFILE_DEV_DEBUG=0`. The menu displays Enter and Alt+Up in the
shortcut column. The before/after frames show the enclosing path changing
by one level and the status bar clearing the previous selection. At this
compact width, the edge of the Ratio heading is clipped. The other
workspace regions remain visible.

[Go at root](windows-x64/01-go-at-root.png) ·
[Enter opens a folder](windows-x64/02-enter-selected-folder.png) ·
[Enter opens a nested folder](windows-x64/03-enter-nested-folder.png) ·
[Go below the root](windows-x64/04-go-in-nested-folder.png) ·
[Enclosing Folder menu command](windows-x64/05-enclosing-menu-item.png) ·
[Alt+Up](windows-x64/06-enclosing-shortcut.png) ·
[Alt+Left revisits the previous location](windows-x64/07-back-to-previous-folder.png) ·
[Replay report](windows-x64/replay.json)

## Linux X11 and Wayland x64

Openbox 3.6.1 on Debian 13 exercised X11. Standalone Mutter 46.2 on Ubuntu
24.04.5 exercised native Wayland. The dark surround is the real virtual
desktop. Captures include the window manager's title bar. The outer Xvfb
screen is 1600 × 1000 at 96 DPI, with an 1180 × 756 light client on Openbox
and an 1100 × 700 light client on Mutter. Both used the same Linux binary,
built with `cargo build --locked -p arcforge` and `CARGO_PROFILE_DEV_DEBUG=0`.

Alt+G opens Go. With the root outline visible, select `Shelf` and press
Enter. Select `Branch` and press Enter again. Choose Enclosing Folder from
Go to return to `Shelf`. Alt+Up returns to the root and Alt+Left returns to
`Shelf`. Both replays preserved the source ZIP byte for byte. The Mutter
client ran with `DISPLAY` unset. Its protocol trace confirmed both keyboard
and pointer input through Wayland.

| Scene | Openbox X11 | Mutter Wayland |
| --- | --- | --- |
| Disabled Go commands at the root | [Frame](linux-openbox-x64/01-go-at-root.png) | [Frame](linux-mutter-x64/01-go-at-root.png) |
| Enter opened `Shelf` | [Frame](linux-openbox-x64/02-enter-selected-folder.png) | [Frame](linux-mutter-x64/02-enter-selected-folder.png) |
| At `Shelf/Branch` | [Frame](linux-openbox-x64/03-enter-nested-folder.png) | [Go menu](linux-mutter-x64/04-go-in-nested-folder.png) |
| Menu item returned to `Shelf` | [Frame](linux-openbox-x64/05-enclosing-menu-item.png) | [Frame](linux-mutter-x64/05-enclosing-menu-item.png) |
| Alt+Up returned to the root | [Frame](linux-openbox-x64/06-enclosing-shortcut.png) | [Frame](linux-mutter-x64/06-enclosing-shortcut.png) |
| Alt+Left revisited `Shelf` | [Frame](linux-openbox-x64/07-back-to-previous-folder.png) | [Frame](linux-mutter-x64/07-back-to-previous-folder.png) |

Use the [Openbox replay](https://github.com/stokaro/arcforge/blob/7a9aa6a78dc770e709d91cf0d3801f7c68c1b38d/scripts/check_linux_archive_go.py)
in an isolated X11 desktop. The [Mutter replay](https://github.com/stokaro/arcforge/blob/62a4ad0fdac15740280f0e3101b2db4a35245c99/scripts/check_mutter_archive_go.py)
uses a nested `mutter --nested --wayland --no-x11 --sm-disable` session.
Use the outer `DISPLAY` for XTEST and screenshot capture, the inner
`WAYLAND_DISPLAY` for the ArcForge client, and a 1440 × 900 virtual monitor.
Set `PRODUCT_SHA` to the verified source before running either script.
The Openbox replay recorded all seven checks, then exited with an error
when the container denied SIGTERM during cleanup. The disposable container
was removed after the report and frames were copied.

[Openbox replay report](linux-openbox-x64/replay.json) ·
[Mutter replay report](linux-mutter-x64/replay.json)

Full GNOME Shell and Plasma Wayland remain unverified. GNOME Shell 46.0
exited during session initialization after `org.gnome.SessionManager` timed
out. Plasma Shell 6.3.6 failed to load glibc with a memory-protection error in
the container. Its KWin-only control reached a Wayland socket but never
produced a readable ArcForge frame. Consumer Windows, ARM64 Windows,
HiDPI, and dark appearance remain unverified for this slice.

The captures use the application source above. The branch also incorporates
[#394](https://github.com/stokaro/arcforge/pull/394) and
[#395](https://github.com/stokaro/arcforge/pull/395). The former adds separate
toolbar visibility settings with the toolbar shown by default, as in these
fresh profiles. The latter adds README screenshots. `cargo xtask check`
passed again on the combined source.
