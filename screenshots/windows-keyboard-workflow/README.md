# Keyboard-only archive workflow on Windows

The [native replay](https://github.com/stokaro/arcforge/actions/runs/48602991915)
drove the whole archive workflow with `SendInput` keyboard events on
Windows Server 2025 Datacenter 24H2 build 26100.33828 x64 (runner image
`win25-vs2026` 20261129.326.1) and Windows 11 25H2 build 26200.9974 ARM64
(`win11-vs2026-arm64` 20261207.238.1; its registry `ProductName` still
reads "Windows 10 Enterprise"). Both used a 1024 × 768 screen at 96 DPI in
light appearance, on a temporary interactive Win32 desktop that the runner
restored on exit. UI Automation, Win32 window queries and the files on disk
observed every step; the replay never invoked a control.

The application is a debug build (`cargo build --locked -p arcforge`) of
`p1/accessibility` at `ac84fd7c8406803bae1dffbc83180e2428fea59d`. The job
checked that the product sources (`crates`, `apps`, `vendor`, the Cargo
manifest and lock, the toolchain file) match that commit before building.
The probe branch commit `94a7e830` ran the
[replay script](../../scripts/check_windows_keyboard_workflow.ps1) through
`scripts/run_windows_native_desktop.ps1 -Check KeyboardWorkflow`, with the
CI-only Mesa llvmpipe OpenGL driver.

## Reproduction

The script writes `Desktop smoke.zip` with stored `Guide.txt` and
`Notes.txt` in a fresh portable home and starts ArcForge empty with a
920 × 610 client at `(24, 24)`.

1. Ctrl+O opens the system **Open archive** dialog owned by the workspace.
   The File name box has focus; Ctrl+A, the typed path and Enter open the
   archive.
2. Down, Down and Up move the selection between the two rows. UI Automation
   focus follows the selected row each time. The rows are `TreeItem`s of the
   "Archive contents" tree in the default Outline view, and the focused row
   reports `IsSelected` through SelectionItem.
3. Ctrl+F focuses Search. Typing `notes` leaves only `Notes.txt`; Ctrl+A,
   Backspace and Escape restore both rows and return focus to the selected
   row.
4. Down selects `Notes.txt`, F2 opens the Rename editor, and Ctrl+A, the new
   name and Enter stage `Notes renamed.txt`. The title gains `*` and the
   source ZIP keeps its hash.
5. Ctrl+Shift+S opens **Save ZIP As**. The typed path and Enter write
   `Desktop smoke edited.zip`, which Python's `zipfile` reads independently:
   `Guide.txt` and `Notes renamed.txt` with the original bytes and valid
   CRCs. The source ZIP is unchanged.
6. Alt+F, Down to **Extract**, Right and Down to **Extract all…** open the
   native folder picker. Enter after a typed folder path opens that folder,
   as the Windows folder picker does, so Tab to **Select Folder** and Enter
   choose it.
7. The native **Extract archive** dialog opens with focus on **Scope**.
   Seven Tab presses pass Choose…, Placement, Folder name, the two folder
   check boxes and Show extraction limits to **Continue…**. Enter opens the
   native **Extract archive entries** TaskDialog; Enter on **Extract**
   writes both files with the saved bytes, and Enter on **Done** closes the
   report.
8. Alt+V, Down to **Sort by**, Right and Down to **Size**, then Enter sort
   the list from the native menu. The column headers are no longer Tab stops
   (#703), so this is the keyboard's way to sort. The order changes from
   `Guide.txt` (36 bytes), `Notes renamed.txt` (26 bytes) to the smaller
   file first. The replay records this step but does not require it.
9. Ctrl+W closes the archive. Both ZIPs keep their hashes.

## Frames

The captures use the workspace's DWM frame (922 × 611) joined with visible
owned dialogs and native popups, so they include native chrome. The Extract
menu frame is 922 × 696 because the submenu extends below the window.

| Scene | Windows 11 ARM64 | Windows Server 2025 x64 |
| --- | --- | --- |
| Empty start | [00](windows-11-arm64/00-empty-start.png) | [00](windows-server-2025-x64/00-empty-start.png) |
| System Open dialog with the typed path | [01](windows-11-arm64/01-system-open.png) | [01](windows-server-2025-x64/01-system-open.png) |
| Arrow-key selection | [02](windows-11-arm64/02-keyboard-browse.png) | [02](windows-server-2025-x64/02-keyboard-browse.png) |
| Filtered Search | [03](windows-11-arm64/03-search.png) | [03](windows-server-2025-x64/03-search.png) |
| Staged rename | [04](windows-11-arm64/04-rename-staged.png) | [04](windows-server-2025-x64/04-rename-staged.png) |
| System Save As dialog | [05](windows-11-arm64/05-system-save-as.png) | [05](windows-server-2025-x64/05-system-save-as.png) |
| Saved copy open | [06](windows-11-arm64/06-saved-copy.png) | [06](windows-server-2025-x64/06-saved-copy.png) |
| Native File → Extract submenu | [07](windows-11-arm64/07-extract-menu.png) | [07](windows-server-2025-x64/07-extract-menu.png) |
| Native folder picker | [08](windows-11-arm64/08-extraction-folder.png) | [08](windows-server-2025-x64/08-extraction-folder.png) |
| Native Extract archive dialog, Continue… focused | [09](windows-11-arm64/09-extraction-options.png) | [09](windows-server-2025-x64/09-extraction-options.png) |
| Native confirmation | [10](windows-11-arm64/10-extract-confirmation.png) | [10](windows-server-2025-x64/10-extract-confirmation.png) |
| Native extraction report | [11](windows-11-arm64/11-extraction-complete.png) | [11](windows-server-2025-x64/11-extraction-complete.png) |
| Native View → Sort by submenu, Size highlighted | [11](windows-11-arm64/11-sort-by-size-menu.png) | [11](windows-server-2025-x64/11-sort-by-size-menu.png) |
| Rows sorted by size | [11](windows-11-arm64/11-sorted-by-size.png) | [11](windows-server-2025-x64/11-sorted-by-size.png) |
| Closed with Ctrl+W | [12](windows-11-arm64/12-closed.png) | [12](windows-server-2025-x64/12-closed.png) |

The [ARM64 report](windows-11-arm64/replay.json) and
[x64 report](windows-server-2025-x64/replay.json) record each step's keys,
the focused element, titles, typed values and focus trails. See the
[ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/48602991915/artifacts/16432373526)
and [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/48602991915/artifacts/16433435942)
for the original files and desktop logs.

Every step passed on both architectures. The View menu in this snapshot has
two items titled **Columns**, the view and the submenu that shows and hides
columns (#708).

An earlier replay of `ae347448`
([run 48560167851](https://github.com/stokaro/arcforge/actions/runs/48560167851))
found that arrow keys left UI Automation focus on the window, that the
drawn Extract window opened without keyboard focus (52 Tab presses to
Continue…), and that Search and Rename had no accessible name. This
snapshot fixes all three. The `cfad2ae9` replay ([run 48567708641](https://github.com/stokaro/arcforge/actions/runs/48567708641))
also passed; its rows were `DataItem`s without a selection item (#688).

The same job ran the archive pointer check
(`scripts/run_windows_native_desktop.ps1 -Check ArchivePointer`, described in
[archive context menu](../archive-context-menu/README.md)) as a regression
check for #688, which changed how it finds rows and reads their selection.
On both architectures a secondary click opened the native context menu,
Preview opened a separate window, a primary click replaced the selection
(read through SelectionItem), and a drag staged `Docs/Alpha.txt` with the
source ZIP unchanged. Its report and frames are in the artifacts only.

Consumer Windows 11 x64, other scales and dark appearance were not run.
