# Compact toolbar overflow

## macOS 26.7.2 ARM64

The packaged `f5a38a76` application ran at 900 × 660 points on a 2× Retina
display. The images include real AppKit window controls and native menus.
The Archive and Files groups show the remaining commands while the Inspector
and selected image stay visible. Test verified the fixture. Add opened the
system picker, and canceling it restored the selection and archive keyboard
focus. Both appearances preserved the source ZIP.

- [Light Archive group](../desktop-workspace/macos-retina-main/toolbar-overflow/light/03-test-submenu.png)
- [Dark Files group](../desktop-workspace/macos-retina-main/toolbar-overflow/dark/06-add-submenu.png)
- [Original frames and replay](https://github.com/stokaro/arcforge/actions/runs/47621959749)

## Windows 11 ARM64

The packaged `6586458b` application ran on build 26200 at 120 DPI with 2.4×
app zoom and Icons and text. The composed window measured 984 × 736 pixels.
The close-ups show the owned Win32 menu. The workspace frame includes the
system title bar. Of the nine toolbar commands, three are on the toolbar and
six are in its overflow. Up highlighted Inspector in the native menu and
Enter hid the pane in both appearances. Guide.txt stayed selected and the
ZIP bytes were unchanged.

- [Light native menu](windows-11-arm64/01-light-focused-inspector.png)
- [Dark native menu](windows-11-arm64/02-dark-focused-inspector.png)
- [Workspace after Enter](windows-11-arm64/03-inspector-closed.png)
- [Original frames and replay](https://github.com/stokaro/arcforge/actions/runs/47697681311)

## GNOME and Plasma Wayland

The Linux packages were built from clean `38c2016e` with `cargo xtask package
--target <target>`. Both desktop sessions used a 900 × 660 requested client
size, 1× display scale, 2.4× app zoom, and Icons and text. The PNGs preserve
the composed session including the window decorations. Save changes appears
disabled because the sample archive has no staged edits.

| Desktop | Light overflow | Dark overflow | Inspector closed |
| --- | --- | --- | --- |
| GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04.5 ARM64 | [Light](gnome-wayland/01-light-overflow.png) | [Dark](gnome-wayland/02-dark-overflow.png) | [Dark](gnome-wayland/03-inspector-closed.png) |
| Plasma and KWin 6.6.7 on Ubuntu 26.04 x64 | [Light](plasma-wayland/01-light-overflow.png) | [Dark](plasma-wayland/02-dark-overflow.png) | [Dark](plasma-wayland/03-inspector-closed.png) |

In both appearances the toolbar keeps Files, Open, and Add files available and
More commands exposes Extract, Save changes, Delete selected, View, Search
archive, and Inspector. The replay verifies the Inspector menu row through
AT-SPI, sends Enter, and checks that the pane closes with README.txt still
selected. A visual highlight alone was insufficient in the [original
replay](https://github.com/stokaro/arcforge/actions/runs/47696118529). The Linux
screenshots show the menu and the resulting workspace. The replay asserts the
AT-SPI focus state separately.

In the Plasma dark capture, KWin's caption stays light and the folder icons
have low contrast against the dark outline. These are visible in the original
session and tracked in the [platform presentation review](https://github.com/stokaro/arcforge/issues/476).

## Reproduce the Linux replay

Use the [probe and workflow at `758522c5`](https://github.com/stokaro/arcforge/tree/758522c5ad620d7138d4a9a461fc71935e9eac9b).
Create the synthetic fixture with `python3 scripts/generate_ui_fixture.py
workspace-demo.zip --images`. Its SHA-256 is
`eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.
Select README.txt, press Ctrl+= fourteen times, and open More commands. Press
Down until Inspector receives focus, then press Enter. The replay compares
the original ZIP bytes and checks the retained selection after dismissal.
[Workflow and original reports](https://github.com/stokaro/arcforge/actions/runs/47697616829)
