# WinUI controls in the ArcForge window

A research build with the `winui` feature (#965). No ArcForge package contains it. The row menu is a `MenuFlyout`, the question is a `ContentDialog`, and the three commands at the bottom right are a `CommandBar`. The window around them is the usual one. What was learned is in the [research note](../../docs/research/winui-hosting.md).

| Desktop | Window | Row menu | Question |
| --- | --- | --- | --- |
| Windows Server 2025 x64 | [light](windows/server-2025-x64/light/01-window.png), [dark](windows/server-2025-x64/dark/01-window.png) | [light](windows/server-2025-x64/light/02-menu.png), [dark](windows/server-2025-x64/dark/02-menu.png) | [light](windows/server-2025-x64/light/03-question.png), [dark](windows/server-2025-x64/dark/03-question.png) |
| Windows 11 ARM64 | [light](windows/11-arm64/light/01-window.png), [dark](windows/11-arm64/dark/01-window.png) | [light](windows/11-arm64/light/02-menu.png), [dark](windows/11-arm64/dark/02-menu.png) | [light](windows/11-arm64/light/03-question.png), [dark](windows/11-arm64/dark/03-question.png) |

[`question-tree.json`](question-tree.json) is what UI Automation reports while the question is open, on x64 in light mode.

macOS and Linux have no pictures here: WinUI exists only on Windows, and their windows do not change.

## Reproduce

The pictures come from GitHub-hosted runners in the run [51286277917](https://github.com/stokaro/arcforge/actions/runs/51286277917), source `8d0b5c0fb`, with a debug build and the runtime beside the program. The screens are 1,024 × 768 at a scale of 1. The runners were Windows Server 2025 24H2 (26100.34034) and Windows 11 on ARM64. The [workflow](../../.github/workflows/probe-winui.yml) runs [`research/winui/check.ps1`](../../research/winui/check.ps1), which takes the pictures. `03-menu.png` and `06-question.png` of the run are `02-menu.png` and `03-question.png` here.
