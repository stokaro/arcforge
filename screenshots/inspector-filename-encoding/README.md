# Inspector filename encoding

The selected entry uses the name recorded in its local ZIP header. The
Inspector encoding control opens the AppKit popup on macOS, the Win32
popup on Windows, and the workspace dropdown in Linux.

| Desktop | Capture | Original evidence |
| --- | --- | --- |
| macOS 26 ARM64, light | [AppKit popup](macos/01-encoding-menu.png), 242 × 322 pixels | [Artifact](https://github.com/stokaro/arcforge/actions/runs/47775349680/artifacts/16040767124) |
| Windows Server 2025 x64, light | [Win32 popup pixels](windows/01-encoding-menu.png), 282 × 292 pixels at 96 DPI | [Artifact](https://github.com/stokaro/arcforge/actions/runs/47775349680/artifacts/16040915233) |
| Ubuntu 24.04 x64 with Openbox on X11, light | [Workspace dropdown](linux-x11/01-encoding-menu.png), 1280 × 800 client pixels | [Artifact](https://github.com/stokaro/arcforge/actions/runs/47775349680/artifacts/16040870670) |

The macOS and Windows frames show the separate native popup window. The
Linux frame shows the rendered workspace client without window decorations.
Windows captured all labels in pixels. Its first UI Automation inspection
returned an empty name for the visible Shift JIS item, so Windows
accessibility acceptance remains open.

The [probe source](https://github.com/stokaro/arcforge/commit/0dc214b18eaabb52f9de2ef888d20aaef0a34914)
adds the driver and observer to the Inspector change. It builds with
`cargo build --locked --target <target> -p arcforge --features native-capture`.
Scene 18 opens the synthetic `filename-evidence.zip`, selects the local
name using the Inspector, and opens the encoding control after the entry
resolves to **Local name.txt**. The ready records confirm the selected
name and zero staged edits. The separate workspace regression applies
another codec to the entry's review and checks that cancellation preserves
the original archive bytes.
