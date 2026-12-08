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

The digest wraps inside the inspector on all three platforms. The compact Windows frame crops the trailing archive columns. The replay covers the Windows Server runner and Openbox X11. [A later replay](#gnome-and-plasma-wayland)
covers GNOME and Plasma Wayland in both appearances. Windows 11 remains
unverified for this control.

## GNOME and Plasma Wayland

The [Wayland replay](https://github.com/stokaro/arcforge/actions/runs/47887357656)
used clean packages from main `77c4f90f68252c473c5475193300f390337344fa`.
The [package run](https://github.com/stokaro/arcforge/actions/runs/47843362081)
retains their build manifests and checksums. The synthetic fixture contains
`Checksum.txt` with the same three bytes as above and a second text entry.

Select `Checksum.txt` and open Info. Copy the CRC32, choose SHA-256, compute
it, and copy it. Open File with Alt+F and click Test Archive. All four
replays read the exact CRC32 and SHA-256 from the Wayland clipboard, reached
the status that both entries were intact, retained the selected row, and
kept the original ZIP byte for byte.

| Desktop | Original composed frames |
| --- | --- |
| GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04 ARM64, 200%, Light and Dark | [Algorithm menu](gnome-wayland-arm64/03-checksum-menu.png) · [SHA-256 result](gnome-wayland-arm64/04-computed-sha256.png) |
| Plasma and KWin 6.6.7 on Ubuntu 26.04 x64, 100%, Light and Dark | [Clean result with the selected entry](plasma-wayland-x64/03-clean-test.png) |

Both sets include native window chrome. GNOME captures are 3000 × 1940
pixels and Plasma captures are 1600 × 1000 pixels. The replay uses AT-SPI
for the Info controls and XTEST for the copy buttons and Test Archive.
It checks the Wayland selection request before reading the clipboard.

In the first Plasma Dark attempt, AT-SPI acknowledged Copy SHA-256 and the
Wayland trace retained the earlier clipboard selection. The pointer replay
published and copied both values. [#41](https://github.com/stokaro/arcforge/issues/41)
tracks verification of the copy action via assistive technology.
[Initial diagnostics](https://github.com/stokaro/arcforge/actions/runs/47886480617) ·
[Replay driver and fixture](https://github.com/stokaro/arcforge/blob/3a2f15c45ef44e881d6a780ed990061ee4ac0d5a/scripts/probe_wayland_checksum.py)
