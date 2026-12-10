# Keyboard-only archive workflow on Windows

The [native replay](https://github.com/stokaro/arcforge/actions/runs/48560167851)
drove the whole archive workflow with `SendInput` keyboard events on
Windows Server 2025 Datacenter 24H2 build 26100.33828 x64 (runner image
`win25-vs2026` 20261129.326.1) and Windows 11 25H2 build 26200.9974 ARM64
(`win11-vs2026-arm64` 20261127.230.1; its registry `ProductName` still
reads "Windows 10 Enterprise"). Both used a 1024 × 768 screen at 96 DPI in
light appearance, on a temporary interactive Win32 desktop that the runner
restored on exit. UI Automation, Win32 window queries and the files on disk
observed every step; the replay never invoked a control.

The application is the clean `ae347448bb4a74c439ee18955ee8c84e77d9f79e`
package from [CI run 48546427509](https://github.com/stokaro/arcforge/actions/runs/48546427509),
checked against its `BUILD-INFO.json`. The probe branch commit
`f6e1dbb5` ran the [replay script](../../scripts/check_windows_keyboard_workflow.ps1)
through `scripts/run_windows_native_desktop.ps1 -Check KeyboardWorkflow`,
with the CI-only Mesa llvmpipe OpenGL driver.

## Reproduction

The script writes `Desktop smoke.zip` with stored `Guide.txt` and
`Notes.txt` in a fresh portable home and starts ArcForge empty with a
920 × 610 client at `(24, 24)`.

1. Ctrl+O opens the system **Open archive** dialog owned by the workspace.
   The File name box has focus; Ctrl+A, the typed path and Enter open the
   archive.
2. Down, Down and Up move the selection between the two rows.
3. Ctrl+F focuses Search. Typing `notes` leaves only `Notes.txt`; Ctrl+A,
   Backspace and Escape restore both rows.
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
7. In the drawn **Extract** window, Tab reaches **Continue…** and Enter opens
   the native **Extract archive entries** TaskDialog. Enter on **Extract**
   writes both files with the saved bytes; Enter on **Done** closes the
   report.
8. Ctrl+W closes the archive. Both ZIPs keep their hashes.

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
| Extract window, Continue… focused | [09](windows-11-arm64/09-extraction-options.png) | [09](windows-server-2025-x64/09-extraction-options.png) |
| Native confirmation | [10](windows-11-arm64/10-extract-confirmation.png) | [10](windows-server-2025-x64/10-extract-confirmation.png) |
| Native extraction report | [11](windows-11-arm64/11-extraction-complete.png) | [11](windows-server-2025-x64/11-extraction-complete.png) |
| Closed with Ctrl+W | [12](windows-11-arm64/12-closed.png) | [12](windows-server-2025-x64/12-closed.png) |

The [ARM64 report](windows-11-arm64/replay.json) and
[x64 report](windows-server-2025-x64/replay.json) record each step's keys,
the focused element, titles, typed values and focus trails. See the
[ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/48560167851/artifacts/16413626162)
and [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/48560167851/artifacts/16413660350)
for the original files and desktop logs.

## Observations

Every step passed on both architectures. Three keyboard gaps remain in
this product snapshot:

- Arrow keys select rows, but UI Automation focus stays on the window, not
  on the selected row. The same is true after Escape leaves Search.
- The Extract window opens without keyboard focus. Reaching **Continue…**
  took 52 Tab presses: 43 through the workspace behind the window, then 9
  inside it. Nine of the stops have no accessible name (see #676).
- The archive Search field and the Rename editor have no accessible name
  (#676).

Consumer Windows 11 x64, other scales and dark appearance were not run.
