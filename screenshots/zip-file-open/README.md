# Open an archive file

Double-click `Documents/Guide.txt` in the archive table. The status bar shows
**Opened Guide.txt in default app · Temporary copy** after the system accepts
the file. These are captures of the ArcForge window after that handoff.

| Platform | Screenshot | Area |
| --- | --- | --- |
| macOS 26 ARM64 | [PNG](macos-26-aarch64-apple-darwin/01-opened-file.png) | 1280 × 884 with AppKit titlebar and toolbar |
| Windows x64 | [PNG](x86_64-pc-windows-msvc/01-opened-file.png) | 1024 × 768 client area |
| Linux x64 | [PNG](x86_64-unknown-linux-gnu/01-opened-file.png) | 1280 × 800 X11 client area |

![ArcForge window after opening Guide.txt on macOS 26](macos-26-aarch64-apple-darwin/01-opened-file.png)

## Capture details

The [native CI run](https://github.com/stokaro/arcforge/actions/runs/46151146819)
used checkout `a6253af3ea72b3aefd10a0e32cce539028ab00c7`, with the same tree
as [the implementation commit](https://github.com/stokaro/arcforge/tree/918295f26c5c10a887196f7db09a42d7069313f7).
All three captures use Glow at scale 1 in light mode. The per-platform records
include OS build, viewport, font faces, application binary and image hashes.

The macOS capture shows the inactive AppKit window after the handoff. The
selected filename, Info/Preview and the bottom status are readable at each
size. The macOS Modified column clips the final timestamp digit. The narrower
Windows table clips Kind and needs horizontal scrolling for the Ratio column.
Toolbar and column differences from the reference are recorded in the
[reference inventory](../../docs/reference/betterzip-6.md).

## Reproduce

Generate the fixture with
`python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`, open it,
expand Documents, and double-click Guide.txt. To repeat the capture, run
`cargo xtask gui-capture --directory target/native-gui/file-open-review`
in a [supported desktop session](../../docs/native-captures.md).

The capture harness invokes the same controller action as the double-click.
It records a successful native handoff and compares the 170-byte copy with
the CRC-verified preview. On Linux a process-local text-file handler also
records the bytes it received, which are compared independently with the source
entry using Python's `zipfile`. Each run compares the source ZIP's SHA-256
before and after the application opens the file.

## Choose Notepad from Windows Open With

On Windows Server 2025 x64 and Windows 11 ARM64, select
`Documents/Guide.txt` in the fixture, right-click, hover over **Open with**
and click **Notepad**. The baseline replay dispatched that native menu choice.
`SHCreateItemFromParsingName` returned `0x80070057` for the extracted file's
mixed-separator path, before it could reach the editor. The Shell accepted the
same synthetic file with native separators in a separate call. The adapter
normalizes the full path and passes it as native UTF-16.
[Baseline replay](https://github.com/stokaro/arcforge/actions/runs/47195494666) ·
[Shell API](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-shcreateitemfromparsingname)

The [fixed replay](https://github.com/stokaro/arcforge/actions/runs/47195985202)
used the pinned probe checkout `80e0cbc`, including production change
`1f0a313` and the installed-icon change under review in
[PR #428](https://github.com/stokaro/arcforge/pull/428). Both architectures ran
at 96 DPI on an isolated interactive desktop. The observer checked the real
native submenu at the item hit point and clicked it with `SendInput`.
UI Automation's `TextPattern` independently read the active Notepad document.

Both copies matched all 170 bytes extracted from the ZIP entry by the verifier.
It checked the source ZIP hash after the handoff and confirmed ArcForge removed
the copy on normal exit. The runner restored the original input desktop.
This replay uses a short local path and the installed Notepad association.
[Windows x64 report](https://github.com/stokaro/arcforge/actions/runs/47195985202/artifacts/15770712837) ·
[Windows ARM64 report](https://github.com/stokaro/arcforge/actions/runs/47195985202/artifacts/15770817510)

### Packaged app after a live Windows scale change

The [packaged baseline](https://github.com/stokaro/arcforge/actions/runs/47508562665)
showed the system Notepad icon on both Windows architectures at 96 DPI.
Clicking it failed with `0x80070057` because the default temporary session
provided a verbatim Windows path. A separate
[Shell control](https://github.com/stokaro/arcforge/actions/runs/47508948385)
resolved the same files using ordinary drive paths.

The [fixed replay](https://github.com/stokaro/arcforge/actions/runs/47510690859)
uses a clean package of `78b7b2f5` from
`cargo xtask package --target <target>` in
[desktop CI](https://github.com/stokaro/arcforge/actions/runs/47509422827).
The [replay script](https://github.com/stokaro/arcforge/blob/e7e4bc78bd22776c3f8522865cfee6d5083b972d/scripts/probe_windows_handoff.ps1)
generates a two-file synthetic ZIP and writes an Internet-zone mark to it.
Open the ZIP in the light appearance, right-click `Guide.txt`, hover over
**Open with**, and click **Notepad**. Change Windows display scale from 100% to
125% with ArcForge still open. Expand the long Unicode folder and repeat the
same action on `Guide-Long.txt`.

The PNGs capture the unobscured Win32 submenu from the screen. ArcForge was
maximized on an isolated interactive desktop. The replay verifies the same
ArcForge window and process at both scales, the native Notepad bitmap, the
document text via UI Automation, and the temporary file bytes and zone mark.
It verifies the source ZIP and its mark after both handoffs and checks that
both copies disappear after ArcForge exits normally. The runner restores the
original desktop and 100% scale.

| Platform | 100%, 127-character path | 125%, 294-character path | Replay report |
| --- | --- | --- | --- |
| Windows Server 2025 x64, build 26100 | [205 × 59 PNG](windows-x64-live/01-dpi-96-submenu.png) | [249 × 71 PNG](windows-x64-live/02-dpi-120-long-submenu.png) | [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/47510690859/artifacts/15928807006) |
| Windows 11 ARM64, build 26200 | [205 × 59 PNG](windows-arm64-live/01-dpi-96-submenu.png) | [249 × 71 PNG](windows-arm64-live/02-dpi-120-long-submenu.png) | [ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/47510690859/artifacts/15929165592) |

The two runs cover a live Windows Display Settings change and local drive
paths. UNC paths and movement between physical monitors are unverified.
