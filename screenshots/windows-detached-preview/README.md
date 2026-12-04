# Detached Preview on Windows

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47252289928)
used Windows 11 ARM64 build 26200 and Windows Server 2025 x64 build 26100
at 96 DPI in light appearance. Each GitHub-hosted runner switched to a
temporary interactive Win32 desktop and restored its original desktop on
exit. The [pinned workflow](https://github.com/stokaro/arcforge/blob/25ca06ab5c69218f400e92c03d1238cf2de20874/.github/workflows/windows-detached-preview-probe.yml)
verifies the package hashes, build targets, and clean published source
`93ed302cd232f68e414006620786c2ac5c036b4e`. That source matches main at
`6fcc56d8` for the application, workspace crates, vendored code, and
dependency lock. The packages are the ones built by the [#449 CI run](https://github.com/stokaro/arcforge/actions/runs/47238827119).

## Reproduction

Run the probe workflow with the named release archives available to the job.
The [replay script](https://github.com/stokaro/arcforge/blob/25ca06ab5c69218f400e92c03d1238cf2de20874/scripts/check_windows_detached_preview.ps1)
generates `PreviewDemo.zip` in a fresh portable home with synthetic
`Guide.txt` and `Notes.txt` entries. The workspace requests a 920 × 610
client and the replay positions it at `(12, 12)` for capture. The Preview
opens with its normal 780 × 540 client and its own Win32 caption.

1. Press Down to select `Guide.txt`, then Space to open **Guide.txt — Preview**.
   Wait for a different foreground HWND from the same application process.
2. Press Ctrl+A and Ctrl+C. Read the system clipboard and compare the entire
   60-byte UTF-8 payload after normalizing Windows line endings. The archive
   still reports one selected row and Preview keeps foreground focus.
3. Use UI Automation to toggle Hex and repeat the keyboard copy. Decode the
   clipboard's Hex columns and compare the same 60 bytes. Use UI Automation
   again to toggle back to **Text (UTF-8)**.
4. Press Escape and verify the Preview disappears and the original workspace
   regains foreground focus. Down selects `Notes.txt` and shows its preview.
   The ZIP contains the original bytes after all four stages.

## Composed frames

The original screenshots use the application windows' DWM frame bounds.
The workspace frame is 922 × 611 and the Preview frame is 782 × 572.
The compact Outline keeps both names visible. The trailing Ratio column
extends beyond the viewport and the horizontal scrollbar remains visible.

| Scene | Windows 11 ARM64 | Windows Server 2025 x64 |
| --- | --- | --- |
| `Guide.txt` selected before Space | [Workspace](windows-11-arm64/01-guide-selected.png) | [Workspace](windows-server-2025-x64/01-guide-selected.png) |
| Titled separate Preview window | [Text](windows-11-arm64/02-detached-text.png) | [Text](windows-server-2025-x64/02-detached-text.png) |
| Hex toggled through UI Automation and selected with Ctrl+A | [Hex](windows-11-arm64/03-detached-hex.png) | [Hex](windows-server-2025-x64/03-detached-hex.png) |
| Archive focus restored, then Down selects `Notes.txt` | [Workspace](windows-11-arm64/04-workspace-focus-restored.png) | [Workspace](windows-server-2025-x64/04-workspace-focus-restored.png) |

The Windows [ARM64 report](windows-11-arm64/replay.json) and
[x64 report](windows-server-2025-x64/replay.json) record the Toggle actions,
clipboard lengths, and return of focus. See the
[ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/47252289928/artifacts/15802781282)
and [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/47252289928/artifacts/15801961369)
for the original captures and desktop restoration logs. Consumer Windows 11
x64, resizing the Preview, monitor scaling, and Narrator speech remain open.
