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
Narrator speech and physical Windows hardware are outside its scope.

## Packaged Windows replay at 125%

Windows Server 2025 x64 (10.0.26100) and Windows 11 ARM64 (10.0.26200) ran
the unsigned ArcForge packages from [clean main `26bdd50f`](https://github.com/stokaro/arcforge/commit/26bdd50fa4219d7fcafb85020ac4d43dd2bdec65)
in hosted native desktops. The [package build](https://github.com/stokaro/arcforge/actions/runs/47722098466)
published the two archives used by the replay. The
[pinned workflow](https://github.com/stokaro/arcforge/blob/49fa679d3397c397515a963edb3d22c130b6d604/.github/workflows/windows-archive-views-473.yml)
checked each archive digest, target, and source revision before running it.

Windows Display Settings applied 125% scaling, with 120 DPI observed in the
workspace and detached Preview windows. Each replay ran with a 900 × 620 DIP
workspace client (1125 × 775 pixels) on a 1280 × 1024 desktop. The workflow
restored 96 DPI and the original 1024 × 768 display mode on both runners.

| Hosted desktop | Light | Dark | Replay evidence |
| --- | --- | --- | --- |
| Windows Server 2025 x64 | [Columns workspace](windows-125/x64/light/columns-selected.png) · [Detached Preview](windows-125/x64/light/columns-preview.png) | [Columns workspace](windows-125/x64/dark/columns-selected.png) · [Detached Preview](windows-125/x64/dark/columns-preview.png) | [Report](windows-125/x64/replay.json) · [Original artifact](https://github.com/stokaro/arcforge/actions/runs/47754843795/artifacts/16030544376) |
| Windows 11 ARM64 | [Columns workspace](windows-125/arm64/light/columns-selected.png) · [Detached Preview](windows-125/arm64/light/columns-preview.png) | [Columns workspace](windows-125/arm64/dark/columns-selected.png) · [Detached Preview](windows-125/arm64/dark/columns-preview.png) | [Report](windows-125/arm64/replay.json) · [Original artifact](https://github.com/stokaro/arcforge/actions/runs/47754843795/artifacts/16031723467) |

List, Flat List, and Columns passed in both appearances on both architectures.
Pointer selection and Space opened each file in detached Preview. Ctrl+A
and Ctrl+C copied all fixture text, Escape returned focus to the selected
row, and Alt+Up in Columns returned to the parent. The source ZIP stayed
byte-identical. The original artifacts also contain the List and Flat List
frames. Each committed PNG matches the source artifact byte for byte.

With both side panes open at this width, Columns can scroll far enough to
partially clip the leading icon in the parent column. The parent row name
and navigation remain usable.
