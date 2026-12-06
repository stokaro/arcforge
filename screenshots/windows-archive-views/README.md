# Compact Windows archive views

Windows Server 2025 x64 (10.0.26100) ran ArcForge at 96 DPI with a 900 × 620
pixel client area. The workspace and detached Preview each include Win32
window chrome. The driver verified their foreground window handles before
capturing the desktop pixels. The selected files came from the synthetic
`Archive Views.zip` fixture.

| View and selected row | Light | Dark |
| --- | --- | --- |
| List, `Docs/List.txt` | [Workspace](light/list-selected.png) · [Preview](light/list-preview.png) | [Workspace](dark/list-selected.png) · [Preview](dark/list-preview.png) |
| Flat List, `Flat.txt` | [Workspace](light/flat-list-selected.png) · [Preview](light/flat-list-preview.png) | [Workspace](dark/flat-list-selected.png) · [Preview](dark/flat-list-preview.png) |
| Columns, `Docs` then `Column.txt` | [Workspace](light/columns-selected.png) · [Preview](light/columns-preview.png) | [Workspace](dark/columns-selected.png) · [Preview](dark/columns-preview.png) |

Ctrl+1, Ctrl+5, and Ctrl+3 select List, Flat List, and Columns. The driver
clicked each row, verified the CRC32 result in the Inspector, and pressed
Space to open the corresponding detached Preview. Ctrl+A and Ctrl+C copied
the exact fixture text after Windows line-ending normalization. Escape returned
focus to the archive window and preserved the selected file and its Inspector
preview. In Columns, the file appeared to the right of `Docs`, and Alt+Up
returned to the parent and cleared the file selection. The ZIP stayed
byte-identical in both replays.

## Replay and provenance

The [Windows replay](https://github.com/stokaro/arcforge/actions/runs/47642901683)
built [clean main `13b1b9ce`](https://github.com/stokaro/arcforge/commit/13b1b9ce4f269f85bc9663ebb4d2d1ed4da6796c)
with Rust 1.100.1, the `x86_64-pc-windows-msvc` target, the debug profile, and
the CI Mesa OpenGL driver. The [pinned workflow](https://github.com/stokaro/arcforge/blob/fe3108e29ec8e27aeceba1e8c7c6dad7671d0735/.github/workflows/windows-archive-views-473.yml)
generates the fixture and invokes the [native Win32 replay](https://github.com/stokaro/arcforge/blob/fe3108e29ec8e27aeceba1e8c7c6dad7671d0735/scripts/probe_windows_archive_views.ps1)
twice, using Windows UI Automation to locate rows and Win32 pointer and
keyboard events to act on them.

The PNGs match the [original artifact](https://github.com/stokaro/arcforge/actions/runs/47642901683/artifacts/15985450390)
byte for byte. The repository normalizes the report files' line endings.
See the [build record](build-info.json), [light replay](light/replay.json),
and [dark replay](dark/replay.json) for the actual dimensions, DPI, clipboard
counts, and focus results. This replay covers the hosted 96-DPI x64 desktop.
Windows 11 hardware, fractional DPI, and Narrator speech are outside its scope.
