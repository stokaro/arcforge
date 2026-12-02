# Windows caption mnemonics and focused text

On Windows, pressing Alt+G while Archive Search contains `marker` opens the native Go menu. The baseline also inserted `g` at the search caret, filtering out the visible file. The fix preserves the query while the menu is open. Escape closes the menu, and typing an ordinary `g` still edits the same field.

## Windows Server 2025 x64

[Hosted before-and-after input run](https://github.com/stokaro/arcforge/actions/runs/46892246418). Windows Server 2025 build `26100`, x64 at 96 DPI in light mode. The unaltered 946 × 652 composed frames include the DWM caption and native Go popup. Glow used the pinned Mesa llvmpipe capture driver. The test scope is the wide integrated DWM title band. The compact title band has a regression test with a focused egui text editor. This change uses a Windows-specific input path. It leaves the macOS and Linux interfaces unchanged.

Both jobs ran `cargo build --locked --target x86_64-pc-windows-msvc -p arcforge`. The baseline was `ebe4ae3106ba18976e2de0f4a99bc0b5cc1009c3`, tree `7a2be1585e375b224cb748b7ca6f5bc49f0fca50`. The fix was `30c74c7808a6ca121f8e64b34a5c8a8ffef945e3`, tree `22818f0db54c2ffe40de538cfb2f9ea5c7db27a5`. The [pinned probe](https://github.com/stokaro/arcforge/blob/af67505370ff0f964871ac4797ae1e51027ffb2c/scripts/check_windows_caption_mnemonic.py) generated `Navigation.zip` with `RootMarker.txt`, `Alpha/AlphaMarker.txt`, and `Alpha/Beta/BetaMarker.txt`. Both jobs checked fixture SHA-256 `a1cb45e2ac60acdc67a486e05af2ee05b76a6a82d9f3b21a21013437a01af82b` before and after the scenario.

The probe enters Alpha/Beta with Win32 clicks, opens Search with Ctrl+F, types `marker`, presses Home, and waits for the query and the matching file. It sends Alt+G and waits for both the open Go menu and the exact text of the focused field. On the fixed build it also sends Escape and a plain `g`. It records the search field independently from text in the archive table.

| State | Baseline | Fixed |
| --- | --- | --- |
| Search focused | [01 Search contains `marker`](windows-server-2025-x64/baseline/01-focused-search.png) | [01 Search contains `marker`](windows-server-2025-x64/fixed/01-focused-search.png) |
| Go opened with Alt+G | [02 Query changed to `gmarker`](windows-server-2025-x64/baseline/02-go-open.png) | [02 Query stays `marker`](windows-server-2025-x64/fixed/02-go-open.png) |
| Escape, then an ordinary `g` | | [03 Query changes to `gmarker`](windows-server-2025-x64/fixed/03-type-after-close.png) |

[Baseline trace](windows-server-2025-x64/baseline/history.json) · [Baseline build](windows-server-2025-x64/baseline/application.json) · [Fixed trace](windows-server-2025-x64/fixed/history.json) · [Fixed build](windows-server-2025-x64/fixed/application.json)

The Go heading opens a native popup below the caption without obscuring Search. Both query states and the matching or empty outline are legible, with the Inspector and Files panes still visible. The menu-bar fallback and the Windows 11 consumer edition are outside this native check.
