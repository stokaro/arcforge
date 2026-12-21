# One archive on three desktops

Open a frame to inspect the original pixels. The first three rows keep
`Documents/Guide.txt` selected in the same archive. The next two show
pending changes and the decision to stay in the document. The last three
show two attempts to extract the same file. The two questions look alike
because Cancel leaves the next operation free to ask again.

| Scene and action | macOS | Windows | Linux |
| --- | --- | --- | --- |
| 01 · File preview | [![macOS, file preview](macos/01-wide.png)](macos/01-wide.png) | [![Windows, file preview](windows/01-wide.png)](windows/01-wide.png) | [![Linux, file preview](linux/01-wide.png)](linux/01-wide.png) |
| 159 · Search for guide | [![macOS, search for guide](macos/02-filtered.png)](macos/02-filtered.png) | [![Windows, search for guide](windows/02-filtered.png)](windows/02-filtered.png) | [![Linux, search for guide](linux/02-filtered.png)](linux/02-filtered.png) |
| 61 · Narrow window | [![macOS, narrow window](macos/03-compact.png)](macos/03-compact.png) | [![Windows, narrow window](windows/03-compact.png)](windows/03-compact.png) | [![Linux, narrow window](linux/03-compact.png)](linux/03-compact.png) |
| 41 · Staged changes | [![macOS, staged changes](macos/04-dark.png)](macos/04-dark.png) | [![Windows, staged changes](windows/04-dark.png)](windows/04-dark.png) | [![Linux, staged changes](linux/04-dark.png)](linux/04-dark.png) |
| 42 · Cancel closing | [![macOS, cancel closing](macos/05-close.png)](macos/05-close.png) | [![Windows, cancel closing](windows/05-close.png)](windows/05-close.png) | [![Linux, cancel closing](linux/05-close.png)](linux/05-close.png) |
| 156 · Decline more memory | [![macOS, decline more memory](macos/06-memory-cancel.png)](macos/06-memory-cancel.png) | [![Windows, decline more memory](windows/06-memory-cancel.png)](windows/06-memory-cancel.png) | [![Linux, decline more memory](linux/06-memory-cancel.png)](linux/06-memory-cancel.png) |
| 157 · Retry and approve | [![macOS, retry and approve](macos/07-memory-continue.png)](macos/07-memory-continue.png) | [![Windows, retry and approve](windows/07-memory-continue.png)](windows/07-memory-continue.png) | [![Linux, retry and approve](linux/07-memory-continue.png)](linux/07-memory-continue.png) |
| 158 · One verified result | [![macOS, one verified result](macos/08-extracted.png)](macos/08-extracted.png) | [![Windows, one verified result](windows/08-extracted.png)](windows/08-extracted.png) | [![Linux, one verified result](linux/08-extracted.png)](linux/08-extracted.png) |

## Reading the comparison

- **Toolbar and search.** The Mac title bar already has a search field. The
  text preview stays in place. The Windows menu shares a row with the
  window controls. Windows and Linux insert a 36-point search row. Only
  the matching file and its parent remain. The selection, verified 170-byte
  content and bottom path survive the change.
- **Files, list and Inspector.** The wide client splits 18/49/33 percent
  between these panes on all three systems. In the 900-point client the
  list keeps 282 points on Mac and Linux and 410 on Windows. The Mac
  toolbar has an overflow control. The Modified column runs past the right
  edge on Mac and Linux. Ratio drops out of view on Windows. The horizontal
  scroll range keeps the extra columns available. On Linux the narrow
  path bar shows the leaf at the expense of the beginning of the path.
- **Text and status.** Compare row baselines, the selected filename,
  disabled commands, the three change marks and the preview separately.
  In dark mode the status shows pending work. The native save question
  still offers Cancel. Windows uses a light TaskDialog over a dark client
  in this session. The last row shows completion, one file and 52 bytes.
  The byte check below is independent of that text.

[ArcForge's desktop comparison](../desktop-control-review/README.md)
and the [reference notes](../../docs/reference/betterzip-6.md) explain the
layout choices. No third-party artwork is included. This is a hosted 1×
comparison. [Physical Retina](https://github.com/stokaro/arcforge/issues/693)
and [Windows controls](https://github.com/stokaro/arcforge/issues/843)
have separate checks.

## Reproduce the frames

All captures use the full ArcForge desktop on December 21, 2026. Each PNG
includes real window chrome. On macOS an attached sheet can include the
parent window. A separate dialog shows just that window. All start with
light application content at 100% scale. Scenes 41 and 42 switch the app
to dark. The last three switch it back to light.

| System and renderer | Outer wide / compact frame in pixels | Clean source and run |
| --- | --- | --- |
| macOS 26.7.3 arm64, AppKit and Metal, window capture with screencapture | 1280×800 / 900×800 | [`fb377c552`](https://github.com/stokaro/arcforge/actions/runs/50803109132) |
| Windows Server 2025 x64, build 26100.34034, visible desktop pixels at 96 dpi | 962×641 / 902×641 | [`e04acb623`](https://github.com/stokaro/arcforge/actions/runs/50815937333) |
| Ubuntu 24.04 arm64, X11, Openbox on Xvfb, Mesa software rendering | 1282×825 / 902×825 | [`19b8f7465`](https://github.com/stokaro/arcforge/actions/runs/50822016407) |

[Frame records](frames.json) give full revisions, artifact IDs, original
filenames, individual dimensions and SHA-256 digests. The first Windows
run lost foreground ownership in scene 41. The table uses the complete
second x64 series. The earlier Linux observer had only the client area
for the workspace. Its replacement checks the owner, title and frame
bounds in the isolated desktop. No retouching, masks or resizing.

Use the [native capture prerequisites and commands](../../docs/native-captures.md)
on each target with the pinned Rust toolchain. The driver builds
`cargo build --locked --target TARGET -p arcforge --features native-capture`
in the debug profile, adding `-p arcforge-alert-gtk` on Linux. Use a fresh
destination per run. Keep both the client frames and the native windows.

```sh
# macOS
cargo xtask gui-capture --directory target/native-gui/workspace-review
# Linux on the isolated X11 desktop
bash scripts/run_linux_gui_capture.sh --target aarch64-unknown-linux-gnu --directory target/native-gui/workspace-review
```

```powershell
# Windows in the desktop runner session
$env:TARGET = "x86_64-pc-windows-msvc"
cargo build --locked --target $env:TARGET -p arcforge --features native-capture
./scripts/prepare_windows_capture_driver.ps1 -Target $env:TARGET
./scripts/run_windows_native_desktop.ps1 -Check Capture -Output "$env:RUNNER_TEMP/workspace-review"
```

The driver creates a fresh fixture with
[`generate_ui_fixture.py`](../../scripts/generate_ui_fixture.py) and the
arguments `workspace-demo.zip --images`. The fixture
digest is `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.
It waits for the selected row, its icons and the verified preview before
taking scene 01. Scene 159 waits for the applied query `guide` and checks
the only matching file. Clear search, narrow the client, zoom to 200%,
then restore the starting dimensions and zoom. The driver compares the
original and restored client pixels from the first row through the
selection. A shifted or clipped rectangle or a changed pixel fails the
check. Run `cargo test --locked -p xtask restored_preview_rows` for the
negative cases. On Linux the full visible 01 and 63 frames also matched
byte for byte. The dark sequence stages a rename, a folder and a copy,
shows only changes, requests Close Archive and cancels in the system dialog.

## Independent input and memory checks

The [replay notes](replays.md) separate real keyboard input in packaged
applications, the controlled memory budget in the capture build, and the
command-line result in the release packages. A displayed button alone
cannot establish that an extraction finished.
