# Choose an action for an existing file

ArcForge opens the action menu for `Documents/README.txt` when the user
activates that row's selector. The selected action is **Keep both**. A second
file has no action yet, so extraction remains unavailable.

| Platform | Frame | What to verify |
| --- | --- | --- |
| macOS 26.7.2 ARM64, 1× light | [AppKit menu](01-macos.png), 140 × 106 | All four commands fit. The system check mark identifies Keep both. |
| Windows Server 2025 x64, 96 DPI light | [Win32 menu](02-windows.png), 184 × 94 | The Win32 radio mark identifies Keep both. UI Automation found four enabled commands. |
| Ubuntu 24.04 x64 with Openbox on X11, 1× light | [ArcForge client area](03-linux.png), 1,280 × 800 | The in-window menu shows the selected choice and the four commands. |

The probe starts with the existing scene 36 fixture and activates the
rendered selector with pointer input. The renderer and platform menu handlers
are the product code from `9c7495e9`. The two existing destination files were
unchanged when each scene was captured. The Mac image is the menu itself at
the AppKit pop-up level. The Windows image is the menu itself as captured
from the desktop; its owner was checked with UI Automation. The Linux client
area uses ArcForge's existing in-window menu.

The Mac and Windows pixels are from the
[macOS artifact](https://github.com/stokaro/arcforge/actions/runs/47748955114/artifacts/16030080330)
and the [Windows artifact](https://github.com/stokaro/arcforge/actions/runs/47748955114/artifacts/16028952422)
on probe commit `18d42242a7e3a3d417625e36f8c2ad6fb8ca750d`.
The [Linux artifact](https://github.com/stokaro/arcforge/actions/runs/47749887828/artifacts/16030295811)
uses probe commit `d69b953538b1186d913ea344adfb53dde8843768`, which waits for
the menu animation to finish before capturing the frame.

These frames cover the per-file menu only. The extraction sheet is still
drawn in the application. This capture does not exercise VoiceOver, Narrator,
or Escape in the native menu.

## Reproduce

On `probe/extraction-conflict-menu-166`, set
`ARCFORGE_CAPTURE_CONFLICT_MENU=1` and use a new output directory.

```sh
cargo xtask gui-capture --target TARGET --directory NEW_DIR
```

On Linux, use the same environment variable with the isolated X11 driver.

```sh
scripts/run_linux_gui_capture.sh --target x86_64-unknown-linux-gnu --directory NEW_DIR
```

The [capture workflow](https://github.com/stokaro/arcforge/blob/18d42242a7e3a3d417625e36f8c2ad6fb8ca750d/.github/workflows/extraction-conflict-menu.yml)
also lists the native prerequisites and Windows software OpenGL preparation.
