# UI Automation tree on Windows

The [native audit](https://github.com/stokaro/arcforge/actions/runs/48602991915)
recorded what UI Automation clients such as Narrator reach in each ArcForge
window. It ran on Windows Server 2025 Datacenter 24H2 build 26100.33828 x64
(runner image `win25-vs2026` 20261129.326.1) and Windows 11 25H2 build
26200.9974 ARM64 (`win11-vs2026-arm64` 20261207.238.1), with a 1024 × 768
screen at 96 DPI in light appearance, on a temporary interactive Win32
desktop. The application is a debug build of `p1/accessibility` at
`ac84fd7c8406803bae1dffbc83180e2428fea59d`, whose product sources the job
checked before building. The probe branch commit `94a7e830` ran
[the audit](../../scripts/check_windows_accessibility_tree.ps1) through
`scripts/run_windows_native_desktop.ps1 -Check AccessibilityTree`.

## Method

The audit opens `Accessibility audit.zip` (stored `Guide.txt` and
`Docs/Notes.txt`) with a requested 1040 × 680 client. The 1024-pixel screen
limits it to 1024 × 680, so the main-window frames are clipped to 993 × 681
at the right screen edge. Keyboard input moves between scenes: Down,
Ctrl+F and Escape; F2 and Escape; Tab and Space for the Inspector tabs;
Ctrl+1 for the List view and Ctrl+2 back to the Outline;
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
contents" container, with the PositionInSet, SizeOfSet and Level of each
visible row read through UIAutomationCore, which the .NET client does not
expose. The summary's `checksum_control` records the Inspector's checksum
control; #665 is listed in `known_issues` unless it is a collapsed
`ComboBox` named "Checksum algorithm" with the value "CRC32". After the
List view scene, `round_trip` records that the File tab shows the file
and that Tab reaches the Info tab's checksum control (#701). Its `tab_cycle`
lists every Tab stop from the Info tab around the window. The audit fails
when the archive list is not one stop right after the location bar's archive
name, or when a column header or a disclosure button is a stop (#703).

## Scenes

| Scene | Window | Controls on screen | ARM64 | x64 |
| --- | --- | --- | --- | --- |
| Main window, `Guide.txt` selected, Search shown | AccessKit | 50 | [PNG](windows-11-arm64/01-main-window.png), [tree](windows-11-arm64/01-main-window.json) | [PNG](windows-server-2025-x64/01-main-window.png), [tree](windows-server-2025-x64/01-main-window.json) |
| Inline Rename editor (F2) | AccessKit | 51 | [PNG](windows-11-arm64/01-rename-editor.png), [tree](windows-11-arm64/01-rename-editor.json) | [PNG](windows-server-2025-x64/01-rename-editor.png), [tree](windows-server-2025-x64/01-rename-editor.json) |
| Inspector Info tab | AccessKit | 51 | [PNG](windows-11-arm64/02-inspector-info.png), [tree](windows-11-arm64/02-inspector-info.json) | [PNG](windows-server-2025-x64/02-inspector-info.png), [tree](windows-server-2025-x64/02-inspector-info.json) |
| Inspector Hex tab | AccessKit | 49 | [PNG](windows-11-arm64/02-inspector-hex.png), [tree](windows-11-arm64/02-inspector-hex.json) | [PNG](windows-server-2025-x64/02-inspector-hex.png), [tree](windows-server-2025-x64/02-inspector-hex.json) |
| List view (Ctrl+1) | AccessKit | 50 | [PNG](windows-11-arm64/02-list-view.png), [tree](windows-11-arm64/02-list-view.json) | [PNG](windows-server-2025-x64/02-list-view.png), [tree](windows-server-2025-x64/02-list-view.json) |
| Settings | Win32 dialog | 11 | [PNG](windows-11-arm64/03-settings.png), [tree](windows-11-arm64/03-settings.json) | [PNG](windows-server-2025-x64/03-settings.png), [tree](windows-server-2025-x64/03-settings.json) |
| System folder picker | Windows | 44 / 45 | [PNG](windows-11-arm64/04-extraction-folder-picker.png), [tree](windows-11-arm64/04-extraction-folder-picker.json) | [PNG](windows-server-2025-x64/04-extraction-folder-picker.png), [tree](windows-server-2025-x64/04-extraction-folder-picker.json) |
| Extract archive options | Win32 dialog | 13 | [PNG](windows-11-arm64/05-extract-window.png), [tree](windows-11-arm64/05-extract-window.json) | [PNG](windows-server-2025-x64/05-extract-window.png), [tree](windows-server-2025-x64/05-extract-window.json) |
| Extraction confirmation | TaskDialog | 5 | [PNG](windows-11-arm64/06-alert-extract-confirmation.png), [tree](windows-11-arm64/06-alert-extract-confirmation.json) | [PNG](windows-server-2025-x64/06-alert-extract-confirmation.png), [tree](windows-server-2025-x64/06-alert-extract-confirmation.json) |
| Extraction report | TaskDialog | 4 | [PNG](windows-11-arm64/07-alert-extraction-report.png), [tree](windows-11-arm64/07-alert-extraction-report.json) | [PNG](windows-server-2025-x64/07-alert-extraction-report.png), [tree](windows-server-2025-x64/07-alert-extraction-report.json) |
| Unsaved changes (Ctrl+W) | TaskDialog | 5 | [PNG](windows-11-arm64/08-alert-unsaved-changes.png), [tree](windows-11-arm64/08-alert-unsaved-changes.json) | [PNG](windows-server-2025-x64/08-alert-unsaved-changes.png), [tree](windows-server-2025-x64/08-alert-unsaved-changes.json) |

The counts match on both architectures except the folder picker. The
[ARM64 summary](windows-11-arm64/accessibility.json) and
[x64 summary](windows-server-2025-x64/accessibility.json) list every finding.
See the [ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/48602991915/artifacts/16432373526)
and [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/48602991915/artifacts/16433435942)
for the original files and desktop logs.

## Findings

The audit does not fail on findings. ArcForge has four in each Outline scene
and one in the List view, the same on both architectures, all "not keyboard
focusable" and all new since `9321e585`
([run 48595964540](https://github.com/stokaro/arcforge/actions/runs/48595964540)),
which had none. They come from #703:

- The rows `Docs` and `Guide.txt` report `IsKeyboardFocusable` false, although
  the selected row holds keyboard focus (#712). The List view rows report
  false too; the audit does not check list items for this.
- The disclosure button "Expand Docs" and the archive name in the path bar
  below the list take clicks only, as #703 intends: Right and Left disclose a
  folder, which the audit does not press, and the location bar above the list
  has the same archive name.

The Tab cycle from the Info tab is:

> Info > Hex > Checksum algorithm > Read the complete preview and verify
> CRC32 > Copy CRC32 > Resize panel > Accessibility audit.zip > Guide.txt >
> File > Edit > View > Go > Help > Files > Open > Add files > Extract >
> Delete selected > View > Search archive > Inspector > Close search >
> Search archive > Search Files > Refresh folder > Pin Folder to Sidebar >
> Desktop > Documents > Downloads > No archives > Resize panel > File

The archive list is the single stop `Guide.txt`, its selected row. The menu
headings File to Help (#710) and the Files pane's items, Desktop to No
archives (#707), are still stops of their own.

In this snapshot two elements are named "Archive contents": a focusable
`Pane` without children, which is the list's Tab stop, and beside it the
`Tree` or `List` that holds the rows. A client that looks the list up by name
alone can get the empty pane.

Settings no longer has gray boxes behind the fallback label and the Recovery
check box (#700).

The remaining `Windows` findings are the title bar's Minimize, Maximize and
Close buttons, each Win32 combo box's Drop Down Button, and the folder
picker's own scroll and filter buttons. Windows does not make any of them a
Tab stop.

What changed since the `cfad2ae9` audit in
[run 48567708641](https://github.com/stokaro/arcforge/actions/runs/48567708641):

- The archive rows sit in a container named "Archive contents" with the
  Selection pattern: a `Tree` of `TreeItem`s in the default Outline view
  and a `List` of `ListItem`s in the List view. Each row has SelectionItem,
  and the focused row reports `IsSelected` (#688). Outline rows also have
  ExpandCollapse: `Docs` is Collapsed and `Guide.txt` a LeafNode. Before,
  the rows were `DataItem`s outside any container, with no selection item.
- Each row reports its position among the visible rows and the container
  their count (#698): in the Outline `Docs` is 1 of 2 and `Guide.txt` 2 of
  2 at Level 1, and in the List view `Guide.txt` is 1 of 2 and
  `Docs/Notes.txt` 2 of 2. The container's other direct children, the five
  column headers (`DataItem`s with Invoke), the `Docs` disclosure `Button`
  "Expand Docs" and the open Rename editor, no longer count.
- The Inspector checksum control is a `ComboBox` named "Checksum algorithm"
  with the value "CRC32", ExpandCollapse state Collapsed and the Selection,
  ExpandCollapse and Value patterns, so `known_issues` is empty (#665).
- After the Ctrl+1 and Ctrl+2 round trip the File tab still shows
  `Guide.txt`, and Tab reaches the checksum control from the Info tab
  (#701).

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

Not covered: expanding and collapsing a folder through ExpandCollapse (the
pattern and state are present but were not invoked), the Columns and Icons
views, the archive list with many rows, the detached Preview window, context menus, other scales and
dark appearance. Narrator speech is
recorded separately in [Narrator reading](../windows-narrator-reading/README.md).
