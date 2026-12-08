# Archive column settings on the desktop

Right-click **Name** to reach **Folders First**, **Auto Size Columns**, and the available metadata columns. Click the **Name** heading twice to sort in each direction. With **Folders First** on, folders precede files at both levels of the outline and each folder keeps its own children. Drag the divider to set a manual width and open the same archive again to confirm that the width is restored.

## Plasma Wayland

[Column menu](plasma/01-column-menu.png) · [Folders First](plasma/02-folders-first.png) · [Manual width](plasma/03-manual-width.png) · [After relaunch](plasma/04-after-relaunch.png) · [Replay](plasma/replay.json)

Plasma and KWin 6.6.7 ran with Breeze Light on Ubuntu 26.04.1 x64 at 1×. The 1180 × 680-point client is shown in original 1600 × 1000 PNGs with KWin window controls and the outer test display margin. The menu exposes the full column list. The Name sort arrow switches direction and the expanded folder stays above its children. The horizontal scrollbar leaves access to the trailing columns once the Name column grows. The selected folder's properties stay visible during the drag.

AT-SPI recorded the order of the three root entries and three children. A held 64-point drag increased the accessible Name heading from 233 to 297 points. The saved column width was 301 points, including the 4-point divider hit area outside the accessible heading. After the settings write, restarting ArcForge restored the 297-point heading and the Folders First setting. The ZIP stayed byte-identical. [Plasma run](https://github.com/stokaro/arcforge/actions/runs/47576689766/job/145851503288)

The Linux development package came from clean CI merge `2e2cb1dd2ccd29550f978388e0094435d990bee1`. The replay compares its tree with `3798bda8987aff1ca40306a8814a8b8462842e4d` on `main` and verifies the published package digest and `BUILD-INFO.json`. [Package run](https://github.com/stokaro/arcforge/actions/runs/47571573831)

## GNOME Wayland at 200%

| State | Light | Dark |
| --- | --- | --- |
| Column menu | [Frame](gnome/light/01-column-menu.png) | [Frame](gnome/01-column-menu.png) |
| Folders First | [Frame](gnome/light/02-folders-first.png) | [Frame](gnome/02-folders-first.png) |
| Manual width | [Frame](gnome/light/03-manual-width.png) | [Frame](gnome/03-manual-width.png) |
| After relaunch | [Frame](gnome/light/04-after-relaunch.png) | [Frame](gnome/04-after-relaunch.png) |

GNOME Shell 46 and Mutter 46.2 ran on Ubuntu 24.04 ARM64 in light and dark appearances. The nested compositor reported a 2880 × 1800 output at 2× and the application received the matching scale. AT-SPI used two device pixels per logical point. A 128-pixel pointer drag grew the Name heading from 233 to 297 logical points, and relaunch restored its width and the folders-first setting. Both sort directions and the grouping of siblings matched the Plasma results. The source ZIP was unchanged. These original 3000 × 1940 frames include the GNOME decorations and the outer display margin. The passing light and dark scenes came from separate jobs. In the first job the light scene timed out before confirming folder expansion. In the second job the dark scene timed out before confirming selection. Both timeouts happened before the sort and drag. [Light replay](gnome/light/replay.json) · [Light job](https://github.com/stokaro/arcforge/actions/runs/47577335780/job/145853560557) · [Dark replay](gnome/replay.json) · [Dark job](https://github.com/stokaro/arcforge/actions/runs/47577014791/job/145852553158)

## Windows 11 at 125%

| State | Light | Dark |
| --- | --- | --- |
| Manual width | [Frame](windows/light/05-manual-width.png) | [Frame](windows/dark/05-manual-width.png) |
| After relaunch | [Frame](windows/light/06-restored-width.png) | [Frame](windows/dark/06-restored-width.png) |

Windows 11 ARM64 build 26200 ran clean source `3798bda8` on an isolated 1024 × 768 desktop. UI Automation measured 120 DPI in the 984 × 736-pixel window. At 2.4× app zoom, Shift+F10 and Menu opened the owned Win32 column menu with the current sentence-case labels. Up and Enter added only Method and returned focus to Name with Guide.txt still selected. At normal app zoom a 60-pixel divider drag changed Name from 180 to 240 pixels. Both normal relaunches restored that width. The fixture kept its original bytes and the desktop returned to 96 DPI. This single-file fixture exercises menu access and resizing. [Native menu frames and replay](../column-keyboard-menu/README.md) · [Windows job](https://github.com/stokaro/arcforge/actions/runs/47577014663/job/145852552100)

## Windows Outline sorting at 96 DPI

The clean `34d194ba` release bundles ran on Windows 11 ARM64 (build 26200)
and Windows Server 2025 x64 (build 26100). Both appearances used a dedicated
interactive desktop at 96 DPI. The original 926 × 653 pixel frames show the
Windows caption and ArcForge workspace. The driver restored the original
desktop after each job.
[Package build](https://github.com/stokaro/arcforge/actions/runs/47960960726) ·
[Replay workflow](https://github.com/stokaro/arcforge/blob/35f2a82e7651977e5a58d664ba3359ebd3f56191/.github/workflows/windows-outline-sort-632.yml)

| Runner | Appearance | Descending with folders first | Ascending after turning folders first off |
| --- | --- | --- | --- |
| Windows 11 ARM64 | Light | [Frame](windows-outline-sort/aarch64/light/04-folders-first-descending.png) | [Frame](windows-outline-sort/aarch64/light/07-restored-ascending.png) |
| Windows 11 ARM64 | Dark | [Frame](windows-outline-sort/aarch64/dark/04-folders-first-descending.png) | [Frame](windows-outline-sort/aarch64/dark/07-restored-ascending.png) |
| Windows Server 2025 x64 | Light | [Frame](windows-outline-sort/x86_64/light/04-folders-first-descending.png) | [Frame](windows-outline-sort/x86_64/light/07-restored-ascending.png) |
| Windows Server 2025 x64 | Dark | [Frame](windows-outline-sort/x86_64/dark/04-folders-first-descending.png) | [Frame](windows-outline-sort/x86_64/dark/07-restored-ascending.png) |

Win32 input expanded Maple using Right, clicked Name in both directions,
and toggled Folders first from the owned column menu. UI Automation measured
five row orders per appearance. With grouping enabled, Maple preceded the
root files and Cedar preceded both files inside Maple. Reversing the sort
kept both folders first. The second toggle restored the original ascending
order. The Inspector and status bar confirmed Willow.txt stayed selected.
The setting reached disk after each toggle and the source ZIP stayed
byte-identical.
[ARM64 inputs and orders](windows-outline-sort/aarch64/replay.json) ·
[x64 inputs and orders](windows-outline-sort/x86_64/replay.json) ·
[Native jobs](https://github.com/stokaro/arcforge/actions/runs/48036811673)

## Reproduce

Create a ZIP with these five file paths and open it in Outline view.

```text
Topaz.txt
Maple/Willow.txt
Maple/Cedar/Hidden.txt
Maple/Birch.txt
Amber.txt
```

Select **Maple**, press **Right**, then click the Name heading twice. Keep **Cedar** collapsed. Check that the ascending order is Amber, Maple, Birch, Cedar, Willow, Topaz, and the descending order is Topaz, Maple, Willow, Cedar, Birch, Amber. Right-click Name and enable Folders First. The descending order becomes Maple, Cedar, Willow, Birch, Topaz, Amber. Drag the Name divider to make it wider and check that Auto Size Columns is now off. Wait for the settings write and relaunch with the same profile to verify the manual width and folders-first setting.
