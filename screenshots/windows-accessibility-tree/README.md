# UI Automation tree on Windows

The [native audit](https://github.com/stokaro/arcforge/actions/runs/48711238117)
recorded what UI Automation clients such as Narrator reach in each ArcForge
window. It ran on Windows Server 2025 Datacenter 24H2 build 26100.33828 x64
(runner image `win25-vs2026` 20261129.326.1) and Windows 11 25H2 build
26200.9974 ARM64 (`win11-vs2026-arm64` 20261127.230.1), with a 1024 × 768
screen at 96 DPI in light appearance, on a temporary interactive Win32
desktop. The application is a debug build of `feat/p1-closeout` at
`e945d3403bc277c76e9cb905afda8506102ee294`, whose product sources the job
checked before building. The probe branch commit `3aa75d67` ran
[the audit](../../scripts/check_windows_accessibility_tree.ps1) through
`scripts/run_windows_native_desktop.ps1 -Check AccessibilityTree`.

## Method

The audit opens `Accessibility audit.zip` (stored `Guide.txt` and
`Docs/Notes.txt`) with a requested 1040 × 680 client. The 1024-pixel screen
limits it to 1024 × 680, so the main-window frames are clipped to 993 × 681
at the right screen edge. The pointer first moves to the empty part of the
list, where no tooltip shows. Keyboard input moves between scenes: Down,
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
patterns, keyboard focusability, enabled and off-screen state, bounds and its
path. An on-screen control without a name, without an action pattern for its
type, or enabled but not keyboard focusable is a finding. Findings are marked
`ArcForge` for AccessKit elements and `Windows` for Win32 and DirectUI
elements. In this snapshot Settings and the extraction options are Win32
dialogs that ArcForge builds, so their findings carry the `Windows` mark too;
they are reviewed below. Static text with an Invoke pattern (egui labels
accept clicks) is counted separately as `text_with_invoke`. Each scene's
`archive_contents` lists the direct children of the "Archive contents"
container, with the PositionInSet, SizeOfSet and Level of each visible row
read through UIAutomationCore, which the .NET client does not expose. Its
`files_tree` holds the same for the Files tree. The summary's
`checksum_control` records the Inspector's checksum control; #665 is listed in
`known_issues` unless it is a collapsed `ComboBox` named "Checksum algorithm"
with the value "CRC32". After the List view scene, `round_trip` records that
the File tab shows the file and that Tab reaches the Info tab's checksum
control (#701). Its `tab_cycle` lists every Tab stop from the Info tab around
the window. The audit fails when the archive list is not one stop right after
the location bar's archive name, or when a column header or a disclosure
button is a stop (#703). It also fails when the Files tree is not one stop or
an item has no position, level or disclosure state (#707).

`pointer_focus` records what a click does to the focus (#703, #720, #725).
`hit_tests` asks UIAutomationCore for the element at the center of controls,
which is what a screen reader does when it follows the pointer or a finger.
The controls next to the two lists, a row of each list and the disclosure
button must be found at their own center (#738). The same test runs over every
button, field, tab, divider, column heading and row that ArcForge draws.

## Scenes

| Scene | Window | Controls on screen | ARM64 | x64 |
| --- | --- | --- | --- | --- |
| Main window, `Guide.txt` selected, Search shown | AccessKit | 49 | [PNG](windows-11-arm64/01-main-window.png), [tree](windows-11-arm64/01-main-window.json) | [PNG](windows-server-2025-x64/01-main-window.png), [tree](windows-server-2025-x64/01-main-window.json) |
| Inline Rename editor (F2) | AccessKit | 50 | [PNG](windows-11-arm64/01-rename-editor.png), [tree](windows-11-arm64/01-rename-editor.json) | [PNG](windows-server-2025-x64/01-rename-editor.png), [tree](windows-server-2025-x64/01-rename-editor.json) |
| Inspector Info tab | AccessKit | 50 | [PNG](windows-11-arm64/02-inspector-info.png), [tree](windows-11-arm64/02-inspector-info.json) | [PNG](windows-server-2025-x64/02-inspector-info.png), [tree](windows-server-2025-x64/02-inspector-info.json) |
| Inspector Hex tab | AccessKit | 48 | [PNG](windows-11-arm64/02-inspector-hex.png), [tree](windows-11-arm64/02-inspector-hex.json) | [PNG](windows-server-2025-x64/02-inspector-hex.png), [tree](windows-server-2025-x64/02-inspector-hex.json) |
| List view (Ctrl+1) | AccessKit | 49 | [PNG](windows-11-arm64/02-list-view.png), [tree](windows-11-arm64/02-list-view.json) | [PNG](windows-server-2025-x64/02-list-view.png), [tree](windows-server-2025-x64/02-list-view.json) |
| Files item after a click, no focus ring | AccessKit | | [PNG](windows-11-arm64/02-files-clicked.png) | [PNG](windows-server-2025-x64/02-files-clicked.png) |
| The same item after Home, with the ring | AccessKit | | [PNG](windows-11-arm64/02-files-key.png) | [PNG](windows-server-2025-x64/02-files-key.png) |
| Settings | Win32 dialog | 11 | [PNG](windows-11-arm64/03-settings.png), [tree](windows-11-arm64/03-settings.json) | [PNG](windows-server-2025-x64/03-settings.png), [tree](windows-server-2025-x64/03-settings.json) |
| System folder picker | Windows | 44 / 45 | [PNG](windows-11-arm64/04-extraction-folder-picker.png), [tree](windows-11-arm64/04-extraction-folder-picker.json) | [PNG](windows-server-2025-x64/04-extraction-folder-picker.png), [tree](windows-server-2025-x64/04-extraction-folder-picker.json) |
| Extract archive options | Win32 dialog | 13 | [PNG](windows-11-arm64/05-extract-window.png), [tree](windows-11-arm64/05-extract-window.json) | [PNG](windows-server-2025-x64/05-extract-window.png), [tree](windows-server-2025-x64/05-extract-window.json) |
| Extraction confirmation | TaskDialog | 5 | [PNG](windows-11-arm64/06-alert-extract-confirmation.png), [tree](windows-11-arm64/06-alert-extract-confirmation.json) | [PNG](windows-server-2025-x64/06-alert-extract-confirmation.png), [tree](windows-server-2025-x64/06-alert-extract-confirmation.json) |
| Extraction report | TaskDialog | 4 | [PNG](windows-11-arm64/07-alert-extraction-report.png), [tree](windows-11-arm64/07-alert-extraction-report.json) | [PNG](windows-server-2025-x64/07-alert-extraction-report.png), [tree](windows-server-2025-x64/07-alert-extraction-report.json) |
| Unsaved changes (Ctrl+W) | TaskDialog | 5 | [PNG](windows-11-arm64/08-alert-unsaved-changes.png), [tree](windows-11-arm64/08-alert-unsaved-changes.json) | [PNG](windows-server-2025-x64/08-alert-unsaved-changes.png), [tree](windows-server-2025-x64/08-alert-unsaved-changes.json) |

The counts match on both architectures except the folder picker. The
[ARM64 summary](windows-11-arm64/accessibility.json) and
[x64 summary](windows-server-2025-x64/accessibility.json) list every finding.
See the [ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/48711238117/artifacts/16487370353)
and [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/48711238117/artifacts/16486312701)
for the original files and desktop logs.

## Findings

The audit does not fail on findings. ArcForge has two in each Outline scene
and one in the List view, the same on both architectures, all "not keyboard
focusable". The disclosure button "Expand Docs" and the archive name in the
path bar below the list take clicks only, as #703 intends: Right and Left
disclose a folder, which the audit does not press, and the location bar above
the list has the same archive name.

The Tab cycle from the Info tab is:

> Info > Hex > Checksum algorithm > Read the complete preview and verify
> CRC32 > Copy CRC32 > Resize panel > Accessibility audit.zip > Guide.txt >
> Files > Open > Add files > Extract > Delete selected > View > Search
> archive > Inspector > Close search > Search archive > Search Files >
> Refresh folder > Pin Folder to Sidebar > Downloads > Resize panel > File

The archive list is the single stop `Guide.txt` and the Files tree the single
stop `Downloads`, their selected rows (#707). Tab passes over the menu
headings (#710).

The rows of both lists report `IsKeyboardFocusable` (#712). The one element
named "Archive contents" is the `Tree` or `List` that holds the rows. The
Files pane is a `Tree` named "Files" whose `TreeItem`s have SelectionItem and
ExpandCollapse, a position among the shown items and a level. "No archives"
is plain text.

After a click on a row, Shift+Tab and Tab leave from the list (#703). A click
on an item of the Files tree focuses it without a focus ring, and the next key
shows the ring: 0 and 376 pixels in the accent color (#725). A click on a
row then gives the archive list the arrow keys (#720).

Hit tests found every listed control at its center, 15 in the Outline and 14
in the List view, among them "Expand Docs" over its row. Of all the controls
that ArcForge draws, 45 in the Outline and 43 in the List view were tested,
and none belonged to another element. On `35b84780`
([run 48696745639](https://github.com/stokaro/arcforge/actions/runs/48696745639))
the buttons beside both lists were not found at their center, because each
list reported the bounds of its whole pane (#738).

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
views, an archive list that scrolls, the detached Preview window, context
menus, other scales and dark appearance. Narrator speech is
recorded separately in [Narrator reading](../windows-narrator-reading/README.md).
