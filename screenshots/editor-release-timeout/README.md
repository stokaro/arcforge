# Editor copy verification timeout

ArcForge gives a batch of temporary copies one verification deadline when
quitting. If it runs out, the native alert offers **Try Again**, **Quit Anyway**,
and **Cancel**. The message explains that copies kept on disk can be offered
for recovery the next time ArcForge opens.

| Platform | Frame | What to verify |
| --- | --- | --- |
| macOS 26 ARM64, 1× light | [AppKit sheet and workspace](01-macos.png), 1,280 × 800 | The sheet stays attached to the dimmed archive window. All three actions and the recovery message are visible. |
| Windows Server 2025 x64, 96 DPI light | [Task dialog](02-windows.png), 352 × 245 | The foreground Windows dialog shows a warning icon and gives keyboard focus to Try Again. |
| Ubuntu 24.04 x64, Openbox/X11, 1× light | [Libadwaita alert](03-linux.png), 389 × 286 | The recovery message wraps inside the dialog. Try Again has the suggested-action style. |

## Source and verification

The fixture is the generated `workspace-demo.zip`. The app opens two temporary
copies of `Documents/Handbook.txt`. A capture-only clock hook advances the
quit batch past the verification deadline so scene 83 exercises the normal
timeout path. Each run verified that both temporary files still existed after
the timeout and that the source ZIP was unchanged. The observer dismissed the
alert after capturing it. These frames cover the timeout alert and retention
at timeout.

The product tree is the #616 merge snapshot
`aabb33d99d41a39bf0a10aed8518da622d1f1a45`. The capture hook and observer
changes are in `0b0b1ab4f120ee2b5aaea8c88296d5d974b52010`; the Windows run adds
the driver preparation order fix in `9bb0396d125f51d4aa5037f72d36152c9473cd1d`.
The original PNGs and run manifests are in the
[macOS artifact](https://github.com/stokaro/arcforge/actions/runs/47746524688/artifacts/16028750946),
[Windows artifact](https://github.com/stokaro/arcforge/actions/runs/47747365547/artifacts/16028931020),
and [Linux artifact](https://github.com/stokaro/arcforge/actions/runs/47746524688/artifacts/16028417262).

On the capture branch, use a new output directory and set
`ARCFORGE_CAPTURE_RELEASE_TIMEOUT=1`. Build the Windows app with
`--features native-capture` and prepare its software OpenGL driver with
`scripts/prepare_windows_capture_driver.ps1` before recording.

```sh
cargo xtask gui-capture --target TARGET --directory NEW_DIR
```

On Linux, use the same environment variable and the isolated X11 driver.

```sh
scripts/run_linux_gui_capture.sh --target x86_64-unknown-linux-gnu --directory NEW_DIR
```
