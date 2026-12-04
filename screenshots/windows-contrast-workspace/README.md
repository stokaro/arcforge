# Windows workspace contrast theme

The Windows desktop owns the contrast setting and its palette. ArcForge uses the system Window and WindowText, ButtonFace and ButtonText, and Highlight and HighlightText pairs on the corresponding surfaces. The archive, selection, and preview stay open while the system palette changes. The saved ArcForge appearance takes effect again when the system leaves contrast mode. [Microsoft contrast themes](https://learn.microsoft.com/en-us/windows/apps/design/accessibility/high-contrast-themes) · [Win32 contrast parameter](https://learn.microsoft.com/en-us/windows/win32/winauto/high-contrast-parameter)

## Native replay

The [baseline run](https://github.com/stokaro/arcforge/actions/runs/47253623960) exercised published build `93ed302cd232f68e414006620786c2ac5c036b4e`. The system Window color changed from `#ffffff` to `#202020`. The archive workspace sample stayed `#ffffff` on both architectures even though the window caption followed the system.

The [candidate run](https://github.com/stokaro/arcforge/actions/runs/47263489247) built `ecb893cf57bcc9e1a4dcd8275dacf493ddbd73df`. Its shipped application sources and manifests match product commit `70e6e0ffc50e3c7717f9b727c4faa54ef12c9d07`. The [workflow](https://github.com/stokaro/arcforge/blob/ecb893cf57bcc9e1a4dcd8275dacf493ddbd73df/.github/workflows/windows-contrast-workspace-probe.yml) runs the [desktop wrapper](https://github.com/stokaro/arcforge/blob/ecb893cf57bcc9e1a4dcd8275dacf493ddbd73df/scripts/probe_windows_contrast_desktop.ps1) and the [workspace driver](https://github.com/stokaro/arcforge/blob/ecb893cf57bcc9e1a4dcd8275dacf493ddbd73df/scripts/check_windows_contrast_workspace.ps1) on an isolated interactive runner desktop.

The driver generates `ContrastDemo.zip` with two stored text entries, opens it in Outline, and selects `Guide.txt` through the real keyboard path. It waits for the selected row and its preview, changes the system setting through `SystemParametersInfo`, and waits for the rendered workspace to match the system Window color before it requests any capture redraw. It disables the contrast theme and waits for the original palette. The wrapper restores the original input desktop and the driver restores the original system setting.

| Desktop | Standard | Contrast | Restored |
| --- | --- | --- | --- |
| Windows 11 ARM64 build 26200 | [Original frame](windows-11-arm64/01-standard.png) | [Original frame](windows-11-arm64/02-system-contrast.png) | [Original frame](windows-11-arm64/03-standard-restored.png) |
| Windows Server 2025 x64 build 26100 | [Original frame](windows-server-2025-x64/01-standard.png) | [Original frame](windows-server-2025-x64/02-system-contrast.png) | [Original frame](windows-server-2025-x64/03-standard-restored.png) |

Each original PNG includes the DWM window chrome. Both runs use 96 DPI, with a 922 × 611 frame in the standard appearance and a 936 × 618 frame with contrast enabled. The workspace sample follows `#ffffff` → `#202020` → `#ffffff`. With contrast enabled the selected row follows the system Highlight `#8ee3f0` and uses HighlightText `#263b50`. The caption, toolbar labels and icons, disclosure, selected filename, right inspector, and text preview remain readable in the captured state. The compact Outline clips trailing metadata horizontally, which remains reachable by scrolling. The frames cover the default dark contrast scheme, one selected text file, and one DPI. The ZIP row timestamps reflect fixture creation on each runner. Additional contrast schemes, detached dialogs, and mixed-DPI movement remain outside this replay.

The shared test `contrast_theme_recolors_the_workspace_and_restores_the_chosen_appearance` verifies selection, ordinary style restoration, the overflow thumb, and the search focus outline. macOS and Linux keep their ordinary appearance paths. The local workspace suite covers those shared style paths. This report contains Windows-only native visual evidence.
