# Keyboard-only archive workflow on Windows

The [native replay](https://github.com/stokaro/arcforge/actions/runs/48711238117)
drove the whole archive workflow with `SendInput` keyboard events on
Windows Server 2025 Datacenter 24H2 build 26100.33828 x64 (runner image
`win25-vs2026` 20261129.326.1) and Windows 11 25H2 build 26200.9974 ARM64
(`win11-vs2026-arm64` 20261127.230.1; its registry `ProductName` still
reads "Windows 10 Enterprise"). Both used a 1024 × 768 screen at 96 DPI in
light appearance, on a temporary interactive Win32 desktop that the runner
restored on exit. UI Automation, Win32 window queries and the files on disk
observed every step. Two kinds of steps are not key presses: UI Automation
`SetFocus` on archive rows and on one menu heading, as a screen reader does
it, and pointer moves that show tooltips and highlights. Nothing was clicked
or invoked.

The application is a debug build (`cargo build --locked -p arcforge`) of
`feat/p1-closeout` at `e945d3403bc277c76e9cb905afda8506102ee294`. The
job checked that the product sources (`crates`, `apps`, `vendor`, the Cargo
manifest and lock, the toolchain file) match that commit before building.
The probe branch commit `3aa75d67` ran the
[replay script](../../scripts/check_windows_keyboard_workflow.ps1) through
`scripts/run_windows_native_desktop.ps1 -Check KeyboardWorkflow`, with the
CI-only Mesa llvmpipe OpenGL driver.

## Reproduction

The script writes `Desktop smoke.zip` with stored `Guide.txt` and
`Notes.txt` in a fresh portable home and starts ArcForge empty with a
920 × 610 client at `(24, 24)`.

1. Ctrl+O opens the system **Open archive** dialog owned by the workspace.
   The File name box has focus; Ctrl+A, the typed path and Enter open the
   archive. Nothing is selected, and UI Automation focus is on the list
   "Archive contents" (#728).
2. Down, Down and Up move the selection between the two rows. UI Automation
   focus follows the selected row each time. The rows are `TreeItem`s of the
   "Archive contents" tree in the default Outline view, and the focused row
   reports `IsSelected` through SelectionItem.
3. Ctrl+F focuses Search. Typing `notes` leaves only `Notes.txt`. Ctrl+C,
   Ctrl+X and Ctrl+V copy, cut and paste in the field. Escape with an empty
   field returns to the list, with nothing selected.
4. Enter in Search goes to the list and keeps the text (#728). Ctrl+F returns
   to the field with the text still in it.
5. Down selects `Notes.txt`, F2 opens the Rename editor, and Ctrl+A, the new
   name and Enter stage `Notes renamed.txt`. The title gains `*` and the
   source ZIP keeps its hash.
6. Alt+Delete, Alt+Backspace, Alt+F2 and Ctrl+Alt+S on that row do nothing:
   the rows, the title, the focus, the windows and the file stay as they were
   (#729).
7. Ctrl+Shift+S opens **Save ZIP As**. The typed path and Enter write
   `Desktop smoke edited.zip`, which Python's `zipfile` reads independently:
   `Guide.txt` and `Notes renamed.txt` with the original bytes and valid
   CRCs. The source ZIP is unchanged.
8. Alt+F, Down to **Extract**, Right and Down to **Extract all…** open the
   native folder picker. Enter after a typed folder path opens that folder,
   as the Windows folder picker does, so Tab to **Select Folder** and Enter
   choose it.
9. The native **Extract archive** dialog opens with focus on **Scope**.
   Seven Tab presses pass Choose…, Placement, Folder name, the two folder
   check boxes and Show extraction limits to **Continue…**. Enter opens the
   native **Extract archive entries** TaskDialog; Enter on **Extract**
   writes both files with the saved bytes, and Enter on **Done** closes the
   report.
10. Alt+V, Down to **Sort by**, Right and Down to **Size**, then Enter sort
    the list from the native menu. The column headers are not Tab stops
    (#703), so this is the keyboard's way to sort. The order changes from
    `Guide.txt` (36 bytes), `Notes renamed.txt` (26 bytes) to the smaller
    file first.
11. Alt+V, **Inspector tab**, **Info** shows that tab (#705). The View menu
    has one item **Columns**, the view, and one **Visible columns** (#708).
12. `SetFocus` on `Guide.txt` selects it and gives it the keyboard (#712).
    After Ctrl+A, `SetFocus` on either row gives that row the keyboard and
    both stay selected; Down then goes on from it (#733).
13. F10 focuses the heading File, Right and Left move between the headings,
    and Down opens the menu. Escape closes it and leaves the focus on the
    heading. Alt+F, Alt+E, Alt+V, Alt+G and Alt+H open the five menus (#710).
14. Tab reaches the Files tree as one stop. The arrow keys, Home and End move
    in it, Right and Left open and close folders, and Enter opens
    `Files pane.zip`, which the script wrote to a folder in Documents (#707).
    Only the selected row is filled. The open archive has a semibold name and
    the description "Open in this window", also when the selection moves on
    (#727). Shift+F10 opens the native menu of the item.
15. With that folder selected, which is not pinned, Unpin Folder, Rename
    Pinned Folder, Move Location Up and Move Location Down are off. Each
    gives the reason "Select a pinned folder first." in its tooltip and in the
    UI Automation property FullDescription. HelpText is empty. The tooltip
    closes when the pointer goes straight to the title bar, and so do the
    highlight of the Help heading there and that of Add files when the
    pointer goes straight to Minimize (#745).
16. Alt+Enter on Pin Folder to Sidebar does nothing (#729). Enter opens the
    system folder panel, twice, and pins two folders. With the only pinned
    folder selected, Unpin Folder and Rename Pinned Folder are on. With the
    second of two selected, Move Location Up is on too. With an archive
    selected, all four are off and give the reason again.
17. Ctrl+Shift+F focuses Search Files, and Escape returns to the item of the
    tree that was selected (#728).
18. Enter opens a folder inside the archive. Alt+Up goes to the enclosing
    folder, Alt+Left back and Alt+Right forward (#729).
19. Ctrl+W closes the archive. Both ZIPs keep their hashes.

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
| List focused after Enter in Search | [03](windows-11-arm64/03-search-left.png) | [03](windows-server-2025-x64/03-search-left.png) |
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
| Native View → Inspector tab submenu | [12](windows-11-arm64/12-inspector-tab-menu.png) | [12](windows-server-2025-x64/12-inspector-tab-menu.png) |
| Both rows selected, the keyboard on one | [12](windows-11-arm64/12-several-selected.png) | [12](windows-server-2025-x64/12-several-selected.png) |
| Menu heading Edit focused | [12](windows-11-arm64/12-menu-bar.png) | [12](windows-server-2025-x64/12-menu-bar.png) |
| File focused after Escape closed its menu | [12](windows-11-arm64/12-menu-closed.png) | [12](windows-server-2025-x64/12-menu-closed.png) |
| Files tree, Documents selected | [13](windows-11-arm64/13-files-folder.png) | [13](windows-server-2025-x64/13-files-folder.png) |
| Files tree, an archive selected | [13](windows-11-arm64/13-files-tree.png) | [13](windows-server-2025-x64/13-files-tree.png) |
| Native menu of the Files item | [13](windows-11-arm64/13-files-item-menu.png) | [13](windows-server-2025-x64/13-files-item-menu.png) |
| Archive opened from Files | [13](windows-11-arm64/13-files-opened.png) | [13](windows-server-2025-x64/13-files-opened.png) |
| Selection moved on, the open archive still semibold | [13](windows-11-arm64/13-files-moved-on.png) | [13](windows-server-2025-x64/13-files-moved-on.png) |
| Tooltip with the reason on Unpin Folder | [13](windows-11-arm64/13-unpin-reason.png) | [13](windows-server-2025-x64/13-unpin-reason.png) |
| System folder panel for Pin Folder to Sidebar | [13](windows-11-arm64/13-pin-folder.png) | [13](windows-server-2025-x64/13-pin-folder.png) |
| Two pinned folders, the second selected | [13](windows-11-arm64/13-pinned-folders.png) | [13](windows-server-2025-x64/13-pinned-folders.png) |
| Archive selected with folders pinned | [13](windows-11-arm64/13-archive-with-pins.png) | [13](windows-server-2025-x64/13-archive-with-pins.png) |
| Closed with Ctrl+W | [14](windows-11-arm64/14-closed.png) | [14](windows-server-2025-x64/14-closed.png) |

The [ARM64 report](windows-11-arm64/replay.json) and
[x64 report](windows-server-2025-x64/replay.json) record each step's keys,
the focused element, titles, typed values and focus trails. See the
[ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/48711238117/artifacts/16487370353)
and [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/48711238117/artifacts/16486312701)
for the original files and desktop logs.

Every step passed on both architectures. On `e1087158`
([run 48710310833](https://github.com/stokaro/arcforge/actions/runs/48710310833))
the same script found #745: the tooltip and both highlights stayed after the
pointer had gone to the title bar. All other steps passed there too.

An earlier replay of `ae347448`
([run 48560167851](https://github.com/stokaro/arcforge/actions/runs/48560167851))
found that arrow keys left UI Automation focus on the window, that the
drawn Extract window opened without keyboard focus (52 Tab presses to
Continue…), and that Search and Rename had no accessible name.

The same job ran two pointer checks, whose reports and frames are in the
artifacts only:

- The archive pointer check (`-Check ArchivePointer`, described in
  [archive context menu](../archive-context-menu/README.md)). A secondary
  click opened the native context menu, Preview opened a separate window, a
  primary click replaced the selection, and a drag staged `Docs/Alpha.txt`
  with the source ZIP unchanged.
- [`scripts/check_windows_marquee.ps1`](../../scripts/check_windows_marquee.ps1),
  which covers a press right after a pointer move (#731). On x64 it ran on
  the runner's own desktop, as in CI.

Not covered: the button order in the native dialogs (#734), consumer
Windows 11 x64, other scales and dark appearance.
