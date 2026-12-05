# Compact Windows command strip

Windows 11 ARM64 build `26200.0` exposed all nine default toolbar controls at
900 × 660 requested logical points and a measured 120 DPI (125%). The
1109 × 817 PNGs show the composed DWM window. The separate popup PNGs
show the ArcForge-owned Win32 menus copied from the desktop. [Original replay artifact](https://github.com/stokaro/arcforge/actions/runs/47354993358/artifacts/15852757965)

| Scene | Light | Dark |
| --- | --- | --- |
| Empty workspace | [Window](light/01-empty-workspace.png) | [Window](dark/01-empty-workspace.png) |
| View at startup | [Menu](light/02-empty-view.png) | [Menu](dark/02-empty-view.png) |
| Outline and selected PNG | [Window](light/03-selected-image.png) | [Window](dark/03-selected-image.png) |
| View with an archive open | [Menu](light/04-archive-view.png) | [Menu](dark/04-archive-view.png) |
| Extract with a selected file | [Menu](light/05-archive-extract.png) | [Menu](dark/05-archive-extract.png) |

The caption and command labels remain readable in both appearances. Files,
Open, View, and Inspector stay enabled at startup. The archive-dependent
controls are dimmed. A pointer click on View in the toolbar opens the native
menu in both states. Its five viewing modes are enabled with the archive
open, and Files pane and Info and preview are available at startup. Extract
offers both selected-file and whole-archive actions when a file is selected.

The compact Outline truncates the selected filename. The full name remains
in the path bar and above the image preview. The Inspector retains the path,
file properties, and collapsed metadata disclosure beneath the preview.
The replay checks command visibility and menu availability.

## Reproduce

Use the [Windows probe at `8544bf5d`](https://github.com/stokaro/arcforge/tree/8544bf5d5c29fee96b58cd70ed71a0ae247e8b9a)
and the [development package from source `0adc1ee1`](https://github.com/stokaro/arcforge/actions/runs/47330331935).
The probe checks the package checksum and clean source identity. It creates
`workspace-demo.zip` with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`
and checks the original fixture SHA-256
`eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e` before use.

Set Windows display scale to 125% through Settings. Start ArcForge with a
fresh profile and resize it to the compact frame. Click View in the command
strip and dismiss it with Escape. Open the fixture and use the arrow keys to
expand Photos and select `Color-study.png`. Wait for the PNG preview and CRC
confirmation. Click Extract and View in the command strip, reading each
owned popup through UI Automation. Repeat in dark appearance. The test
confirmed the fixture was unchanged and restored the original 96 DPI and
1024 × 768 display mode. [Normalized replay and PNG hashes](replay.json)

## Pending recapture for #502 menus

The View menu's Open Preview Window is now Open preview window, in
sentence case as the rest of the Windows menus. The View images above still
show the title case, until the next Windows capture replaces them.
