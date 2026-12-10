# UI Automation tree on Windows

The [native audit](https://github.com/stokaro/arcforge/actions/runs/48560167851)
recorded what UI Automation clients such as Narrator reach in each ArcForge
window. It ran on Windows Server 2025 Datacenter 24H2 build 26100.33828 x64
(runner image `win25-vs2026` 20261129.326.1) and Windows 11 25H2 build
26200.9974 ARM64 (`win11-vs2026-arm64` 20261127.230.1), with a 1024 × 768
screen at 96 DPI in light appearance, on a temporary interactive Win32
desktop. The application is the clean
`ae347448bb4a74c439ee18955ee8c84e77d9f79e` package from
[CI run 48546427509](https://github.com/stokaro/arcforge/actions/runs/48546427509);
the probe branch commit `f6e1dbb5` ran
[the audit](../../scripts/check_windows_accessibility_tree.ps1) through
`scripts/run_windows_native_desktop.ps1 -Check AccessibilityTree`.

## Method

The audit opens `Accessibility audit.zip` (stored `Guide.txt` and
`Docs/Notes.txt`) with a requested 1040 × 680 client. The 1024-pixel screen
limits it to 1024 × 680, so the main-window frames are clipped to 993 × 681
at the right screen edge. Keyboard input moves between scenes: Down,
Ctrl+F and Escape; F2 and Escape; Tab and Space for the Inspector tabs;
Ctrl+Comma and Alt+F4 for Settings; Alt+F and the arrow keys for
**Extract all…**; Tab and Enter through the extraction windows; Tab to the
row, Delete and Ctrl+W for the unsaved-changes alert, which Escape cancels.

For each scene [`windows_uia_tree.ps1`](../../scripts/windows_uia_tree.ps1)
walks the window's control view with Windows PowerShell 5.1. Its .NET
Framework client loads the Win32 client-side providers, so TaskDialog and
common dialog buttons appear as buttons, as Narrator sees them through
UIAutomationCore. The .NET client in PowerShell 7 reports them as plain
panes; the scene's `focused` field comes from that client.

Each element records control type, name, automation id, class, framework,
patterns, keyboard focusability, enabled and off-screen state, bounds and
its path. An on-screen control without a name, without an action pattern
for its type, or enabled but not keyboard focusable is a finding. Findings
are marked `ArcForge` for AccessKit elements and `Windows` for title bars
and system dialogs. Static text with an Invoke pattern (egui labels accept
clicks) is counted separately as `text_with_invoke`.

## Scenes

| Scene | Controls on screen | ArcForge findings | ARM64 | x64 |
| --- | --- | --- | --- | --- |
| Main window, `Guide.txt` selected, Search shown | 56 | 7 | [PNG](windows-11-arm64/01-main-window.png), [tree](windows-11-arm64/01-main-window.json) | [PNG](windows-server-2025-x64/01-main-window.png), [tree](windows-server-2025-x64/01-main-window.json) |
| Inline Rename editor (F2) | 57 | 8 | [PNG](windows-11-arm64/01-rename-editor.png), [tree](windows-11-arm64/01-rename-editor.json) | [PNG](windows-server-2025-x64/01-rename-editor.png), [tree](windows-server-2025-x64/01-rename-editor.json) |
| Inspector Info tab | 57 | 7 | [PNG](windows-11-arm64/02-inspector-info.png), [tree](windows-11-arm64/02-inspector-info.json) | [PNG](windows-server-2025-x64/02-inspector-info.png), [tree](windows-server-2025-x64/02-inspector-info.json) |
| Inspector Hex tab | 55 | 8 | [PNG](windows-11-arm64/02-inspector-hex.png), [tree](windows-11-arm64/02-inspector-hex.json) | [PNG](windows-server-2025-x64/02-inspector-hex.png), [tree](windows-server-2025-x64/02-inspector-hex.json) |
| Settings window | 10 | 1 | [PNG](windows-11-arm64/03-settings.png), [tree](windows-11-arm64/03-settings.json) | [PNG](windows-server-2025-x64/03-settings.png), [tree](windows-server-2025-x64/03-settings.json) |
| System folder picker | 44 / 45 | 0 | [PNG](windows-11-arm64/04-extraction-folder-picker.png), [tree](windows-11-arm64/04-extraction-folder-picker.json) | [PNG](windows-server-2025-x64/04-extraction-folder-picker.png), [tree](windows-server-2025-x64/04-extraction-folder-picker.json) |
| Drawn Extract window | 68 | 8 | [PNG](windows-11-arm64/05-extract-window.png), [tree](windows-11-arm64/05-extract-window.json) | [PNG](windows-server-2025-x64/05-extract-window.png), [tree](windows-server-2025-x64/05-extract-window.json) |
| Extraction confirmation TaskDialog | 5 | 0 | [PNG](windows-11-arm64/06-alert-extract-confirmation.png), [tree](windows-11-arm64/06-alert-extract-confirmation.json) | [PNG](windows-server-2025-x64/06-alert-extract-confirmation.png), [tree](windows-server-2025-x64/06-alert-extract-confirmation.json) |
| Extraction report TaskDialog | 4 | 0 | [PNG](windows-11-arm64/07-alert-extraction-report.png), [tree](windows-11-arm64/07-alert-extraction-report.json) | [PNG](windows-server-2025-x64/07-alert-extraction-report.png), [tree](windows-server-2025-x64/07-alert-extraction-report.json) |
| Unsaved-changes TaskDialog (Ctrl+W) | 5 | 0 | [PNG](windows-11-arm64/08-alert-unsaved-changes.png), [tree](windows-11-arm64/08-alert-unsaved-changes.json) | [PNG](windows-server-2025-x64/08-alert-unsaved-changes.png), [tree](windows-server-2025-x64/08-alert-unsaved-changes.json) |

The counts are the same on both architectures except the folder picker.
The [ARM64 summary](windows-11-arm64/accessibility.json) and
[x64 summary](windows-server-2025-x64/accessibility.json) list every finding.
See the [ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/48560167851/artifacts/16413626162)
and [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/48560167851/artifacts/16413660350)
for the original files and desktop logs.

## Findings

ArcForge's own findings, the same on both architectures:

- Unnamed and keyboard focusable: the archive Search field, the Rename
  editor, the Extract window's folder-name field, the Settings
  **Archive filename fallback** combo box, the five column dividers in the
  table header and the empty area below the rows. Tracked in #676.
- The Hex view's horizontal scroll bar has no name.
- Wrong roles, not flagged by the rules above: the toolbar commands (Open,
  Add files, Extract, View, Save changes, Delete selected) expose Toggle with
  state Off, and the Inspector and Settings tabs are toggle buttons rather
  than tab items. Tracked in #677.
- Known issue #665: the Inspector checksum control is a plain `Button`
  named `CRC32`, without a purpose label or pop-up role.

The menu bar, toolbar, Files pane, Inspector properties, archive rows
(`DataItem` with Toggle for selection), pane dividers (`Separator` with
RangeValue), Settings check box and buttons, and the Extract window's radio
buttons, check boxes and buttons all have names. The TaskDialog buttons are
named, focusable buttons with Invoke. Windows findings are the title bar
buttons and the folder picker's own scroll and filter buttons, which Windows
does not make Tab stops.

Not covered: the archive list with many rows, the detached Preview window,
context menus, other scales and dark appearance. Narrator speech is
recorded separately in [Narrator reading](../windows-narrator-reading/README.md).
