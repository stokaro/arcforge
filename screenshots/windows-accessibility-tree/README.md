# UI Automation tree on Windows

The [native audit](https://github.com/stokaro/arcforge/actions/runs/48587259166)
recorded what UI Automation clients such as Narrator reach in each ArcForge
window. It ran on Windows Server 2025 Datacenter 24H2 build 26100.33828 x64
(runner image `win25-vs2026` 20261129.326.1) and Windows 11 25H2 build
26200.9974 ARM64 (`win11-vs2026-arm64` 20261127.230.1), with a 1024 × 768
screen at 96 DPI in light appearance, on a temporary interactive Win32
desktop. The application is a debug build of `p1/accessibility` at
`8b1c658cd66aebc01d6ada32303efff354cd10f4`, whose product sources the job
checked before building. The probe branch commit `a1b276ea` ran
[the audit](../../scripts/check_windows_accessibility_tree.ps1) through
`scripts/run_windows_native_desktop.ps1 -Check AccessibilityTree`.

## Method

The audit opens `Accessibility audit.zip` (stored `Guide.txt` and
`Docs/Notes.txt`) with a requested 1040 × 680 client. The 1024-pixel screen
limits it to 1024 × 680, so the main-window frames are clipped to 993 × 681
at the right screen edge. Keyboard input moves between scenes: Down,
Ctrl+F and Escape; F2 and Escape; Tab and Space for the Inspector tabs;
Ctrl+Comma and Alt+F4 for Settings; Alt+F and the arrow keys for
**Extract all…**; Tab and Enter through the extraction dialogs; Tab to the
row, Delete and Ctrl+W for the unsaved-changes alert, which Escape cancels.

For each scene [`windows_uia_tree.ps1`](../../scripts/windows_uia_tree.ps1)
walks the window's control view with Windows PowerShell 5.1. Its .NET
Framework client loads the Win32 client-side providers, so Win32 dialog
controls appear with their real types, as Narrator sees them through
UIAutomationCore. The .NET client in PowerShell 7 reports them as plain
panes; the scene's `focused` field comes from that client.

Each element records control type, name, automation id, class, framework,
patterns, keyboard focusability, enabled and off-screen state, bounds and
its path. An on-screen control without a name, without an action pattern
for its type, or enabled but not keyboard focusable is a finding. Findings
are marked `ArcForge` for AccessKit elements and `Windows` for Win32 and
DirectUI elements. In this snapshot Settings and the extraction options are
Win32 dialogs that ArcForge builds, so their findings carry the `Windows`
mark too; they are reviewed below. Static text with an Invoke pattern (egui
labels accept clicks) is counted separately as `text_with_invoke`. Each
scene's `archive_contents` lists the direct children of the "Archive
contents" container, and the summary's `checksum_control` records the
Inspector's checksum control; #665 is listed in `known_issues` only while
that control is still a plain button.

## Scenes

| Scene | Window | Controls on screen | ARM64 | x64 |
| --- | --- | --- | --- | --- |
| Main window, `Guide.txt` selected, Search shown | AccessKit | 50 | [PNG](windows-11-arm64/01-main-window.png), [tree](windows-11-arm64/01-main-window.json) | [PNG](windows-server-2025-x64/01-main-window.png), [tree](windows-server-2025-x64/01-main-window.json) |
| Inline Rename editor (F2) | AccessKit | 51 | [PNG](windows-11-arm64/01-rename-editor.png), [tree](windows-11-arm64/01-rename-editor.json) | [PNG](windows-server-2025-x64/01-rename-editor.png), [tree](windows-server-2025-x64/01-rename-editor.json) |
| Inspector Info tab | AccessKit | 51 | [PNG](windows-11-arm64/02-inspector-info.png), [tree](windows-11-arm64/02-inspector-info.json) | [PNG](windows-server-2025-x64/02-inspector-info.png), [tree](windows-server-2025-x64/02-inspector-info.json) |
| Inspector Hex tab | AccessKit | 49 | [PNG](windows-11-arm64/02-inspector-hex.png), [tree](windows-11-arm64/02-inspector-hex.json) | [PNG](windows-server-2025-x64/02-inspector-hex.png), [tree](windows-server-2025-x64/02-inspector-hex.json) |
| Settings | Win32 dialog | 11 | [PNG](windows-11-arm64/03-settings.png), [tree](windows-11-arm64/03-settings.json) | [PNG](windows-server-2025-x64/03-settings.png), [tree](windows-server-2025-x64/03-settings.json) |
| System folder picker | Windows | 44 / 45 | [PNG](windows-11-arm64/04-extraction-folder-picker.png), [tree](windows-11-arm64/04-extraction-folder-picker.json) | [PNG](windows-server-2025-x64/04-extraction-folder-picker.png), [tree](windows-server-2025-x64/04-extraction-folder-picker.json) |
| Extract archive options | Win32 dialog | 13 | [PNG](windows-11-arm64/05-extract-window.png), [tree](windows-11-arm64/05-extract-window.json) | [PNG](windows-server-2025-x64/05-extract-window.png), [tree](windows-server-2025-x64/05-extract-window.json) |
| Extraction confirmation | TaskDialog | 5 | [PNG](windows-11-arm64/06-alert-extract-confirmation.png), [tree](windows-11-arm64/06-alert-extract-confirmation.json) | [PNG](windows-server-2025-x64/06-alert-extract-confirmation.png), [tree](windows-server-2025-x64/06-alert-extract-confirmation.json) |
| Extraction report | TaskDialog | 4 | [PNG](windows-11-arm64/07-alert-extraction-report.png), [tree](windows-11-arm64/07-alert-extraction-report.json) | [PNG](windows-server-2025-x64/07-alert-extraction-report.png), [tree](windows-server-2025-x64/07-alert-extraction-report.json) |
| Unsaved changes (Ctrl+W) | TaskDialog | 5 | [PNG](windows-11-arm64/08-alert-unsaved-changes.png), [tree](windows-11-arm64/08-alert-unsaved-changes.json) | [PNG](windows-server-2025-x64/08-alert-unsaved-changes.png), [tree](windows-server-2025-x64/08-alert-unsaved-changes.json) |

The counts match on both architectures except the folder picker. The
[ARM64 summary](windows-11-arm64/accessibility.json) and
[x64 summary](windows-server-2025-x64/accessibility.json) list every finding.
See the [ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/48587259166/artifacts/16425938601)
and [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/48587259166/artifacts/16426061146)
for the original files and desktop logs.

## Findings

No ArcForge finding remains on either architecture. The Hex view's
horizontal scroll bar, the last finding on `cfad2ae9`, is now named
"Horizontal scroll bar". It exposes only Invoke, so a UI Automation client
cannot read or set its position through RangeValue.

The remaining `Windows` findings are the title bar's Minimize, Maximize and
Close buttons, each Win32 combo box's Drop Down Button, and the folder
picker's own scroll and filter buttons. Windows does not make any of them a
Tab stop.

What changed since the `cfad2ae9` audit in
[run 48567708641](https://github.com/stokaro/arcforge/actions/runs/48567708641):

- The archive rows sit in a `Tree` named "Archive contents" with the
  Selection pattern. In the default Outline view each row is a `TreeItem`
  with SelectionItem and ExpandCollapse, and the focused row reports
  `IsSelected` (#688). Before, the rows were `DataItem`s outside any
  container, with no selection item.
- The tree's direct children are the five column headers (`DataItem`s with
  Invoke), the `Docs` disclosure `Button` "Expand Docs", the rows and, while
  it is open, the Rename editor. Narrator counts all of them in a row's
  position (#698).
- The Inspector checksum control is a `ComboBox` named "Checksum algorithm,
  CRC32" with Selection and ExpandCollapse, so `known_issues` is empty
  (#665).

What the `cfad2ae9` audit already read, compared with the `ae347448` audit in
[run 48560167851](https://github.com/stokaro/arcforge/actions/runs/48560167851):

- The archive Search field is "Search archive" and the Rename editor
  "New name". The column dividers and the empty list area are no longer in
  the control view (#676).
- The toolbar commands are plain buttons with Invoke and no Toggle. The
  Inspector tabs are a `Tab` named "Inspector" with File, Info and Hex as
  `TabItem`s that report their selection (#677).
- Settings is a Win32 dialog: a tab control with General and Toolbar tab
  items, the **Archive filename fallback** combo box named by its label, a
  check box and buttons, all named.
- The extraction options are a Win32 dialog: Scope and Placement combo
  boxes, the Folder name field, three check boxes and the buttons are named
  and are Tab stops.
- TaskDialog buttons are named, focusable buttons with Invoke.

Not covered: the List view, the folder row's ExpandCollapse state and
actions (the pattern is present but was not invoked), the archive list with
many rows, the detached Preview window, context menus, other scales and
dark appearance. Narrator speech is
recorded separately in [Narrator reading](../windows-narrator-reading/README.md).
