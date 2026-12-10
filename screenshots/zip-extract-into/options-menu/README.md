# File policy in extraction options

Choose an existing folder and open **If a file exists**. The menu shows
**Ask**, **Replace**, **Replace if newer**, **Keep both**, and **Skip**.
The selected value is **Ask**. Opening the menu leaves each existing file
unchanged.

| Desktop | Capture | Original evidence |
| --- | --- | --- |
| macOS 26 ARM64, light | [AppKit menu](01-macos.png), 140 × 130 pixels | [Artifact](https://github.com/stokaro/arcforge/actions/runs/47766603215/artifacts/16036158128) |
| Windows Server 2025 x64, light | [Win32 menu](02-windows.png), 184 × 116 pixels | [Artifact](https://github.com/stokaro/arcforge/actions/runs/47766603215/artifacts/16037025664) |
| Ubuntu 24.04 x64 with Openbox on X11, light | [Workspace popup](03-linux.png), 1280 × 800 client pixels | [Artifact](https://github.com/stokaro/arcforge/actions/runs/47766603215/artifacts/16036756313) |

The two native menu frames capture the OS popup window by itself. The Linux
frame captures the ArcForge client area, including its workspace popup.

The [capture source](https://github.com/stokaro/arcforge/commit/240b362237b5e2acfd8238bc87418f633f5d2f1f)
adds an input driver and observer to product commit
[`719d4ec5`](https://github.com/stokaro/arcforge/commit/719d4ec596f1e4c82b08b94146e190650af2504f).
Scene 35 of the native capture fixture selects **Documents** in
`workspace-demo.zip`, chooses the **Projects** destination, and clicks the
rendered file policy control. The archived reports record editing state and
the unchanged destination on all three platforms. The screenshot replay
covers the file policy; tests exercise the folder and duplicate-name menus.
