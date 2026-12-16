# Pop-up buttons and their menus

Every short list of choices in ArcForge is a pop-up button (#166). The
button shows the current value and a disclosure mark, and screen readers
hear it as a pop-up button whose name is its purpose and whose value is
the current choice, for example "Checksum algorithm" and "CRC32" (#665).
AT-SPI gives a combo box no text value, so on Linux the name carries both,
"Checksum algorithm, CRC32". Its menu is an AppKit menu on macOS
and a Win32 menu on Windows. Linux has no toolkit host for the egui
window, so ArcForge draws the menu there, as it does the window's other
menus. No egui combo box remains.

| Desktop | Capture | Original evidence |
| --- | --- | --- |
| macOS 26.7.2 ARM64, light, 1600 × 1200 at 1× | [AppKit menu](macos/01-inspector-encoding-menu.png), 242 × 322 pixels. [Window with the menu](macos/02-inspector-encoding-window.png), 1280 × 969 pixels | [Artifact](https://github.com/stokaro/arcforge/actions/runs/48563474427/artifacts/16413992314) |
| Windows Server 2025 x64, light, 96 DPI | [Win32 menu](windows/01-inspector-encoding-menu.png), 282 × 292 pixels. [Client with the button](windows/02-inspector-encoding-button.png), 960 × 640 client pixels | [Artifact](https://github.com/stokaro/arcforge/actions/runs/48563474427/artifacts/16415030979) |
| Ubuntu 24.04 x64 with Openbox on X11, light, 1× | [Inspector encoding menu](linux-x11/01-inspector-encoding-menu.png) and [extraction policy menu](linux-x11/02-extract-policy-menu.png), 1280 × 800 client pixels each | [Artifact](https://github.com/stokaro/arcforge/actions/runs/48563474427/artifacts/16413624559) |

The macOS and Windows menu frames are the separate native menu windows.
The macOS window frame includes the window and the menu below the
Inspector's **Selected archive name** button. The Windows button frame
and the Linux frames are client pixels without window decorations; the
Linux menus are drawn inside the client.

Scene 18 opens the synthetic `filename-evidence.zip`, selects the
local-header name of **Local name.txt** in the Inspector and opens the
encoding pop-up button. Each ready record reports the menu's presentation
(`native` on macOS and Windows, `drawn` on Linux) and its 13 items. No
item is checked because the entry uses a recorded name, not a codec. The
Win32 menu names Shift JIS **Japanese (SJIS, WHATWG)** so UI Automation
exposes the whole label. Scene 35 opens the drawn Extract sheet on Linux
and its **If a file exists** button; the menu lists Ask, Replace, Replace
if newer, Keep both and Skip, with Ask marked.

All frames come from run 48563474427 of probe commit
[`1c384579`](https://github.com/stokaro/arcforge/commit/1c3845791385c299928e5ef7c34faac4973c2cab),
which adds an `ARCFORGE_CAPTURE_PICKER_MENU` driver to the capture scenes
on top of the change. The build is
`cargo build --locked --target <target> -p arcforge --features native-capture`,
and the scenes run with `cargo xtask gui-capture` (macOS, Windows) or
`scripts/run_linux_gui_capture.sh` (Linux) and
`ARCFORGE_CAPTURE_PICKER_MENU=inspector-encoding` or
`inspector-encoding,extract-policy`. The probe branch was deleted after
the runs.

Review at native size: the AppKit and Win32 menus use the system font and
spacing and show every label in full. The Linux menus are crisp at 1×, list every item without
clipping and stay inside the window. The Linux drawn menus are the
documented exception for a window without a toolkit host.

The [VoiceOver replay](../macos-accessibility-tree/README.md#choosing-a-filename-encoding)
checks UTF-8 before and after applying the filename review on macOS 15 and
26. The [Narrator replay](../windows-narrator-reading/README.md#narrator-reading-the-pop-up-menus)
checks checksum selection and canceling the filename menu on Windows x64
and ARM64. The three-desktop [visual review](https://github.com/stokaro/arcforge/issues/680)
remains open. These menu captures used hosted runners at 1×.
