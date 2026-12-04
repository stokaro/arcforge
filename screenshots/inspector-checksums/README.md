# Inspector file checksums

Select a saved file, open **Info**, choose **SHA-256** in the checksum menu, and click **Compute**. The inspector shows the digest below the controls. Click **Copy SHA-256** and compare the system clipboard with the known digest of the fixture. The menu still offers the entry's recorded CRC32. [User workflow](../../docs/zip-browser.md#copy-a-files-sha-256)

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47332422343) built the normal Glow desktop application with `cargo build --locked --target "$TARGET" -p arcforge`. Diagnostic checkout [`b8905401`](https://github.com/stokaro/arcforge/tree/b89054010544bb8144106120a03fe54b9e404a65) has the same `apps` and `crates` trees as application revision `702f467a3c26a0fb3d3a56130aad4dd089f8d978`. Each replay opened the same synthetic `checksum-demo.zip` with fresh preferences and copied the exact SHA-256 of `abc` through the system clipboard.

```python
from zipfile import ZipFile, ZipInfo

with ZipFile("checksum-demo.zip", "x") as archive:
    archive.writestr(ZipInfo("Checksum.txt", (2026, 1, 15, 10, 30, 0)), b"abc")
```

| Environment | Original captures | Replay evidence |
| --- | --- | --- |
| macOS 26.7.2 ARM64 build 25G332 at 1×, light appearance | [AppKit menu](macos-26-arm64/01-algorithm-menu.png) and [1280 × 800 window](macos-26-arm64/02-sha256.png) | Quartz clicks and Return, then `NSPasteboard` readback. [Artifact](https://github.com/stokaro/arcforge/actions/runs/47332422343/artifacts/15841710088) |
| Windows Server 2025 x64 at 96 DPI, light appearance | [Win32 menu](windows-server-2025-x64/01-algorithm-menu.png) and [962 × 651 window](windows-server-2025-x64/02-sha256.png) | UI Automation located the controls and confirmed both items in the owned popup. Native pointer input selected SHA-256, computed and copied it. [Artifact](https://github.com/stokaro/arcforge/actions/runs/47332422343/artifacts/15841555986) |
| Ubuntu 24.04 x64 with Openbox X11 at 96 DPI, light appearance | [1282 × 825 window](linux-openbox-x64/01-sha256.png) | XTEST input and X11 clipboard readback. [Artifact](https://github.com/stokaro/arcforge/actions/runs/47332422343/artifacts/15840110518) |

The digest wraps inside the inspector on all three platforms. The compact Windows frame crops the trailing archive columns. The replay covers the Windows Server runner and Openbox X11. Windows 11, GNOME and KDE Plasma Wayland, higher display scales, and dark appearance remain unverified for this control.
