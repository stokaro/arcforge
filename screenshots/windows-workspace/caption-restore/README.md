# Native Maximize and Restore on the extended Windows frame

[Product source](https://github.com/stokaro/arcforge/tree/c214078a26e5d383ca3c013125b9f994b82157ed) · [Windows 11 ARM64](https://github.com/stokaro/arcforge/actions/runs/52863295788) · [Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/52863300718) · [ARM64 measurements](arm64.json) · [x64 measurements](x64.json) · [Checksums](SHA256SUMS)

The regular debug executable uses the existing Win32 frame. The scripts use an interactive hosted desktop, mouse input, UI Automation and WM_NCHITTEST. PNG files are captures of the visible frame including the system buttons. Each JSON records the OS build, executable digest and driver commit.

## Windows 11 ARM64 · light · 150%

Open Field notes.zip (SHA-256 `c0e4ed3004cef1880eea533105e00371827b44e83a189527591838e89dd24ca4`), sort by name and select Illustrations / Alpine lake.png. The [driver](https://github.com/stokaro/arcforge/blob/c214078a26e5d383ca3c013125b9f994b82157ed/scripts/caption_layout.ps1) samples 80 pixel rows through each glyph, clicks Maximize and Restore and presses Win+Left. The [earlier run](https://github.com/stokaro/arcforge/actions/runs/52857943109) returned HTCLIENT on the visible Restore glyph. A click left the window maximized.

| Action | Frame bounds on the desktop | Minimize, Maximize or Restore, Close |
| --- | --- | --- |
| [idle](arm64-idle.png) | [37, 28, 1573, 949] | [8, 9, 20] |
| [hover](arm64-hover.png) | [37, 28, 1573, 949] | [8, 9, 20] |
| [max](arm64-max.png) | [0, 0, 1920, 1008] | [8, 9, 20] |
| [restore](arm64-restore.png) | [37, 28, 1573, 949] | [8, 9, 20] |
| [left](arm64-left.png) | [0, 0, 960, 1008] | [8, 9, 20] |

The PNG before maximizing and after restoring is byte-identical.

Win+Left is a keyboard snap check. This does not certify the Snap Layouts flyout on pointer hover.

## Windows Server 2025 x64 · light · live scaling

The [scale script](https://github.com/stokaro/arcforge/blob/c214078a26e5d383ca3c013125b9f994b82157ed/scripts/check_windows_workspace_scale.ps1) keeps the same document window open, checks the three system targets, clicks Maximize and Restore before and after the Windows display scale change and checks the frame returns to its starting bounds. The subsequent rename and Save As check verifies the output bytes and unchanged source.

- [96 DPI · maximize](x64-01-original-100-maximize.png) · bounds before clicking [31, 24, 1881, 1005] · hits [8, 9, 20]
- [96 DPI · restore](x64-01-original-100-restore.png) · bounds before clicking [0, 0, 1920, 1032] · hits [8, 9, 20]
- [144 DPI · maximize](x64-02-scaled-150-maximize.png) · bounds before clicking [10, 1, 1910, 998] · hits [8, 9, 20]
- [144 DPI · restore](x64-02-scaled-150-restore.png) · bounds before clicking [0, 0, 1920, 1008] · hits [8, 9, 20]
