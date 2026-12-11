# Archive preview in the File Explorer preview pane

ArcForge's preview handler (#97) shows an archive's folder hierarchy in File Explorer's preview pane. Explorer's preview host lends the selected file as a stream. The scenes show both ways the core reads such a stream (#646, #647): a ZIP read in place, and RAR, 7z, TAR and .tar.gz read from a private copy of at most 256 MiB. A TAR one byte over that limit is refused. The other scenes cover the remaining message states, keyboard use, hidden items, resizing, quick selection, dark mode, high contrast, and a TAR that changes while the preview copies it. At 125% that TAR's rows need a scroll bar, and Date modified shows the date alone. Every scene was captured twice on each system: at 100% display scale (96 DPI) and at 125% (120 DPI).

## Run and source

- Run: [48177312429](https://github.com/stokaro/arcforge/actions/runs/48177312429), jobs `Explorer preview x86_64-pc-windows-msvc` and `Explorer preview aarch64-pc-windows-msvc`.
- Source: branch commit `e87ed7de`. The run's commit `9fe97d4e` adds only `.github/workflows/preview-handler-probe.yml` and `scripts/probe_preview_handler_scale.ps1` on top of it. Neither is part of the branch: the workflow runs the same check script as the native CI job, once at 100% and once at 125%, and the scale script changes the display scale between the two runs and restores it afterward.
- Toolchain: Rust 1.100.1, the pinned `Cargo.lock`.
- Each job first ran `cargo test --locked --target <target> -p arcforge-preview-windows`: 61 tests passed, including the registry tests. It then built `cargo build --locked --release --target <target> -p arcforge-preview-windows` and ran [`scripts/check_windows_preview_handler.ps1`](../../../scripts/check_windows_preview_handler.ps1) against the DLL at both scales.

| | x64 | ARM64 |
| --- | --- | --- |
| System | Windows Server 2025 Datacenter 24H2, build 26100.33828 | Windows 11 Enterprise 25H2, build 26200.9974. The registry's `ProductName` reads "Windows 10 Enterprise", as on every Windows 11 |
| Runner image | `win25-vs2026 20261129.326.1` | `win11-vs2026-arm64 20261127.230.1` |
| `arcforge_preview.dll` | 12,591,616 bytes, SHA-256 `af9463982e22d131906f48a4bcaa50ed82f57ede97a564c201e85d50c9507b3b` | 10,962,944 bytes, SHA-256 `221df94dc5da9b2ede2492aa7613c4e90339ab23f3c15fd4d4a4e5d35a06c605` |
| Time zone | UTC | Pacific (UTC−8) |
| Report at 100% | [preview-handler.json](windows-server-2025-x64/preview-handler.json) | [preview-handler.json](windows-11-arm64/preview-handler.json) |
| Report at 125% | [preview-handler.json](windows-server-2025-x64-125/preview-handler.json), [scale-125.json](windows-server-2025-x64-125/scale-125.json) | [preview-handler.json](windows-11-arm64-125/preview-handler.json), [scale-125.json](windows-11-arm64-125/scale-125.json) |

On both systems the display is 1024 × 768. At 100% the work area is 1024 × 720; the script places the Explorer window at 16, 16 with 992 × 688 pixels, the DWM frame is 978 × 681, and the preview window is 274 × 520 at screen position 726, 152. At 125% the work area is 1024 × 708, the window is 992 × 676, and the preview window is 342 × 466 at 657, 186. The preview window is per-monitor DPI aware (v2) and reports 96 and 120 DPI. Apps use the light theme except in scenes 21 and 22. Explorer shows the folder in Details view with file name extensions on. The preview pane is on from the start: the script writes Explorer's `DetailsContainer` setting before the window opens, with the value Explorer saves when the pane is shown, and puts the old value back at the end. Alt+P, and then a new window, remain as fallbacks; no run below needed them. Explorer opens the pane from the setting at 274 px at 100%. In earlier runs, where Alt+P opened it, it was 299 px.

The 125% scale was set through the display configuration's scale step, which is what Settings > Display changes: the display offered 100% and 125%, and a new per-monitor-aware window got 120 DPI before the second run started (`scale-125.json`). The scale was set back to 100% after it. Explorer's own process was already running when the scale changed.

## Fixtures

[`scripts/generate_preview_handler_fixtures.py`](../../../scripts/generate_preview_handler_fixtures.py) writes the archives on the runner:

- `Vacation Photos.zip`: the shared native-preview fixture, 963 bytes. Its TAR and .tar.gz copies hold the same scene.
- `Solid.7z` and `Field Notes.rar`: from the committed core fixtures.
- `Locked Headers.rar`: encrypted headers.
- `Encrypted.zip`: one entry flagged as encrypted.
- `Empty.zip`, `Damaged.zip` (no central directory) and `Not an Archive.7z` (text).
- `Many Entries.zip` (50,010 entries) and `Too Many Entries.zip` (100,010 entries, over the ZIP reader's limit).
- `Over the Copy Limit.tar`: 268,435,457 bytes.
- `Changing.tar`, for scenes 23 to 25, written with `--changing` when those scenes start: 12 zero-filled members of 10 MiB, 125,836,288 bytes, named "Version 1 - part 01.bin" to "part 12.bin". A second version in the runner's temporary folder has the same length and layout, with "Version 2" in each name, so an overwrite in place changes only the names. An outline that mixed the two would list both. Scenes 26 and 27 use a third copy of version 1 in the temporary folder. All three files are removed after the scenes.

The ZIP entries carry MS-DOS times, 2024-01-02 03:04:06, which the pane shows as stored. TAR and RAR times are UTC and are shown in the runner's time zone. So the TAR rows read 1/2/2024 3:04 AM on x64 and 1/1/2024 7:04 PM on ARM64. Explorer's own Date modified column shows when the script created the fixtures, so it differs between runs.

## Files

Every scene has two PNGs from one capture:

- `NN-scene.png` is the Explorer window with its DWM chrome: title bar, command bar, navigation pane, the items view and the preview pane. The script captures it with `PrintWindow` and `PW_RENDERFULLCONTENT`, cut to the DWM frame bounds. It is not a screen grab: on the ARM64 runner a topmost `Shell_OOBEProxy` window covers the screen, and the x64 run uses the same method.
- `NN-scene-pane.png` is the preview window's client area, cut from the same image. It contains no system chrome.

Scene 25 shows Explorer's own message, with no preview window, so it has only the window file, named `-no-preview`. Scenes 26 and 27 do not come from Explorer: the check hosts the handler in its own process, in a plain 640 × 420 Win32 window titled "ArcForge preview host" on a per-monitor-aware thread. Their window file is that window with its DWM frame, captured the same way, and the pane file is the preview window's client area.

The folders without a suffix hold the 100% run and those ending in `-125` the 125% run. The PNGs are the run's artifact files, unchanged. The JSON reports were written with CRLF line endings, and the repository's attributes store them with LF.

## Readiness

The script selects each file through Explorer's Shell view: `SelectItem` with select, deselect others, ensure visible and focus. It then waits for all of these:

- a new `ArcForgeArchivePreview` window for this selection (a file already shown keeps its window);
- the window is visible and was read without error;
- it shows an outline with rows, or a message other than "Reading the archive…";
- the scene's own condition, an outline or a message.

After that it waits another 400 ms and captures. In scene 23 the window the check waits for is the one Explorer creates when it previews the file again after the write. Scene 25 never gets a preview window, so the check waits its full 30 s and captures Explorer's message. The in-process host of scenes 26 and 27 waits the same way for its own preview window. Each scene records the names of Explorer's selected items, and the check fails unless the selection is exactly the scene's file; with file name extensions on, every window capture shows the selected file by its full name, such as `Field Notes.rar`. Every scene below but 25 settled this way on both systems at both scales. The rows, summary and message text it read matched between the two systems for every scene.

## Scenes at 100%

| | Scene | x64 | ARM64 | Shown |
| --- | --- | --- | --- | --- |
| 01 | First selection after Alt+P | [window](windows-server-2025-x64/01-first-selection.png) · [pane](windows-server-2025-x64/01-first-selection-pane.png) | [window](windows-11-arm64/01-first-selection.png) · [pane](windows-11-arm64/01-first-selection-pane.png) | `Vacation Photos.zip` outline |
| 02 | ZIP read in place | [window](windows-server-2025-x64/02-zip-read-in-place.png) · [pane](windows-server-2025-x64/02-zip-read-in-place-pane.png) | [window](windows-11-arm64/02-zip-read-in-place.png) · [pane](windows-11-arm64/02-zip-read-in-place-pane.png) | empty, Trip Photos, Readme.txt; "7 items, 26 bytes, 4 hidden", the check box under it |
| 03 | TAR through the copy | [window](windows-server-2025-x64/03-tar-copy.png) · [pane](windows-server-2025-x64/03-tar-copy-pane.png) | [window](windows-11-arm64/03-tar-copy.png) · [pane](windows-11-arm64/03-tar-copy-pane.png) | Same folders; "6 items, 16 bytes, 2 hidden", the check box under it |
| 04 | .tar.gz through the copy | [window](windows-server-2025-x64/04-tar-gz-copy.png) · [pane](windows-server-2025-x64/04-tar-gz-copy-pane.png) | [window](windows-11-arm64/04-tar-gz-copy.png) · [pane](windows-11-arm64/04-tar-gz-copy-pane.png) | "6 items, 16 bytes, 2 hidden" on its own line, the check box under it |
| 05 | 7z through the copy | [window](windows-server-2025-x64/05-7z-copy.png) · [pane](windows-server-2025-x64/05-7z-copy-pane.png) | [window](windows-11-arm64/05-7z-copy.png) · [pane](windows-11-arm64/05-7z-copy-pane.png) | Docs, Empty, Blank.txt, README.txt; "5 items, 60 bytes" and the check box on one line |
| 06 | RAR through the copy | [window](windows-server-2025-x64/06-rar-copy.png) · [pane](windows-server-2025-x64/06-rar-copy-pane.png) | [window](windows-11-arm64/06-rar-copy.png) · [pane](windows-11-arm64/06-rar-copy-pane.png) | Field Notes; "7 items, 2.24 KB" and the check box on one line |
| 07 | TAR over the 256 MiB copy limit | [window](windows-server-2025-x64/07-tar-over-copy-limit.png) · [pane](windows-server-2025-x64/07-tar-over-copy-limit-pane.png) | [window](windows-11-arm64/07-tar-over-copy-limit.png) · [pane](windows-11-arm64/07-tar-over-copy-limit-pane.png) | "This archive is too large to preview"; "Explorer previews RAR, 7z and TAR archives up to 256 MB. This one is 256 MB (268,435,457 bytes). Open it in ArcForge to browse it." |
| 08 | RAR with encrypted headers | [window](windows-server-2025-x64/08-rar-password.png) · [pane](windows-server-2025-x64/08-rar-password-pane.png) | [window](windows-11-arm64/08-rar-password.png) · [pane](windows-11-arm64/08-rar-password-pane.png) | "This archive is protected by a password"; how to enter one in ArcForge |
| 09 | ZIP with an encrypted entry | [window](windows-server-2025-x64/09-zip-encrypted-entry.png) · [pane](windows-server-2025-x64/09-zip-encrypted-entry-pane.png) | [window](windows-11-arm64/09-zip-encrypted-entry.png) · [pane](windows-11-arm64/09-zip-encrypted-entry-pane.png) | "2 items, 27 bytes, 1 encrypted", the check box under it |
| 10 | Empty ZIP | [window](windows-server-2025-x64/10-empty.png) · [pane](windows-server-2025-x64/10-empty-pane.png) | [window](windows-11-arm64/10-empty.png) · [pane](windows-11-arm64/10-empty-pane.png) | "This archive is empty"; "0 items, 0 bytes" |
| 11 | Damaged ZIP | [window](windows-server-2025-x64/11-damaged.png) · [pane](windows-server-2025-x64/11-damaged-pane.png) | [window](windows-11-arm64/11-damaged.png) · [pane](windows-11-arm64/11-damaged-pane.png) | "This archive is damaged and can't be read"; "Invalid archive: invalid Zip archive: No CDFH found." |
| 12 | Not an archive | [window](windows-server-2025-x64/12-not-an-archive.png) · [pane](windows-server-2025-x64/12-not-an-archive-pane.png) | [window](windows-11-arm64/12-not-an-archive.png) · [pane](windows-11-arm64/12-not-an-archive-pane.png) | "ArcForge can't preview this file"; "Unsupported archive operation: no registered provider recognized this archive." |
| 13 | Over the entry limit | [window](windows-server-2025-x64/13-too-many-entries.png) · [pane](windows-server-2025-x64/13-too-many-entries-pane.png) | [window](windows-11-arm64/13-too-many-entries.png) · [pane](windows-11-arm64/13-too-many-entries-pane.png) | "This archive is too large to preview"; "It has more entries or data than a preview reads. Open it in ArcForge to browse it." |
| 14 | 50,010 entries | [window](windows-server-2025-x64/14-many-entries.png) · [pane](windows-server-2025-x64/14-many-entries-pane.png) | [window](windows-11-arm64/14-many-entries.png) · [pane](windows-11-arm64/14-many-entries-pane.png) | Folder 00 to Folder 09; "50,010 items, 0 bytes" |
| 15 | Before the keyboard steps | [window](windows-server-2025-x64/15-keyboard-start.png) · [pane](windows-server-2025-x64/15-keyboard-start-pane.png) | [window](windows-11-arm64/15-keyboard-start.png) · [pane](windows-11-arm64/15-keyboard-start-pane.png) | The ZIP outline |
| 16 | After Home, Down, Right | [window](windows-server-2025-x64/16-keyboard-expanded.png) · [pane](windows-server-2025-x64/16-keyboard-expanded-pane.png) | [window](windows-11-arm64/16-keyboard-expanded.png) · [pane](windows-11-arm64/16-keyboard-expanded-pane.png) | Trip Photos expanded and focused |
| 17 | Show hidden items | [window](windows-server-2025-x64/17-hidden-items-shown.png) · [pane](windows-server-2025-x64/17-hidden-items-shown-pane.png) | [window](windows-11-arm64/17-hidden-items-shown.png) · [pane](windows-11-arm64/17-hidden-items-shown-pane.png) | .private and \_\_MACOSX shown; "11 items, 43 bytes" |
| 18 | Window at 900 × 560 | [window](windows-server-2025-x64/18-resized-900x560.png) · [pane](windows-server-2025-x64/18-resized-900x560-pane.png) | [window](windows-11-arm64/18-resized-900x560.png) · [pane](windows-11-arm64/18-resized-900x560-pane.png) | Pane 274 × 392 |
| 19 | Window back at 992 × 688 | [window](windows-server-2025-x64/19-resized-992x688.png) · [pane](windows-server-2025-x64/19-resized-992x688-pane.png) | [window](windows-11-arm64/19-resized-992x688.png) · [pane](windows-11-arm64/19-resized-992x688-pane.png) | Pane 274 × 520 |
| 20 | After 37 quick selections | [window](windows-server-2025-x64/20-after-quick-selection.png) · [pane](windows-server-2025-x64/20-after-quick-selection-pane.png) | [window](windows-11-arm64/20-after-quick-selection.png) · [pane](windows-11-arm64/20-after-quick-selection-pane.png) | The RAR selected last, its outline shown |
| 21 | Dark mode for apps | [window](windows-server-2025-x64/21-dark.png) · [pane](windows-server-2025-x64/21-dark-pane.png) | [window](windows-11-arm64/21-dark.png) · [pane](windows-11-arm64/21-dark-pane.png) | Dark list colors |
| 22 | High contrast | [window](windows-server-2025-x64/22-high-contrast.png) · [pane](windows-server-2025-x64/22-high-contrast-pane.png) | [window](windows-11-arm64/22-high-contrast.png) · [pane](windows-11-arm64/22-high-contrast-pane.png) | System contrast colors |
| 23 | `Changing.tar` overwritten while the copy runs | [window](windows-server-2025-x64/23-changed-while-copying.png) · [pane](windows-server-2025-x64/23-changed-while-copying-pane.png) | [window](windows-11-arm64/23-changed-while-copying.png) · [pane](windows-11-arm64/23-changed-while-copying-pane.png) | Explorer gave way to the writer and previewed the file again: version 2, "12 items, 120 MB" |
| 24 | `Changing.tar` again, after `Empty.zip` | [window](windows-server-2025-x64/24-changed-file-again.png) · [pane](windows-server-2025-x64/24-changed-file-again-pane.png) | [window](windows-11-arm64/24-changed-file-again.png) · [pane](windows-11-arm64/24-changed-file-again-pane.png) | Version 2 |
| 25 | `Changing.tar` open for writing before it is selected | [window](windows-server-2025-x64/25-changed-with-writer-open-no-preview.png) | [window](windows-11-arm64/25-changed-with-writer-open-no-preview.png) | Explorer's own "This file can't be previewed."; the handler is not called, so there is no pane file |
| 26 | In-process host, written beside the copy | [window](windows-server-2025-x64/26-changed-in-process.png) · [pane](windows-server-2025-x64/26-changed-in-process-pane.png) | [window](windows-11-arm64/26-changed-in-process.png) · [pane](windows-11-arm64/26-changed-in-process-pane.png) | "The file changed while it was being read" and "Select it again to see its current contents." |
| 27 | In-process host, a new preview of the same file | [window](windows-server-2025-x64/27-changed-in-process-again.png) · [pane](windows-server-2025-x64/27-changed-in-process-again-pane.png) | [window](windows-11-arm64/27-changed-in-process-again.png) · [pane](windows-11-arm64/27-changed-in-process-again-pane.png) | Version 2 |

Scene 18's window capture is 886 × 553 and scene 19's is 978 × 681: the DWM frame bounds after each resize, which the script cut to.

## Scenes at 125%

The same scenes at 120 DPI. The DWM frame is 976 × 668. Scene 18's window capture is 884 × 552, and scene 19 restores the window to 992 × 676, the size the script chose for the smaller work area.

| | Scene | x64 | ARM64 | Shown |
| --- | --- | --- | --- | --- |
| 01 | First selection after Alt+P | [window](windows-server-2025-x64-125/01-first-selection.png) · [pane](windows-server-2025-x64-125/01-first-selection-pane.png) | [window](windows-11-arm64-125/01-first-selection.png) · [pane](windows-11-arm64-125/01-first-selection-pane.png) | `Vacation Photos.zip` outline |
| 02 | ZIP read in place | [window](windows-server-2025-x64-125/02-zip-read-in-place.png) · [pane](windows-server-2025-x64-125/02-zip-read-in-place-pane.png) | [window](windows-11-arm64-125/02-zip-read-in-place.png) · [pane](windows-11-arm64-125/02-zip-read-in-place-pane.png) | empty, Trip Photos, Readme.txt; "7 items, 26 bytes, 4 hidden", the check box under it |
| 03 | TAR through the copy | [window](windows-server-2025-x64-125/03-tar-copy.png) · [pane](windows-server-2025-x64-125/03-tar-copy-pane.png) | [window](windows-11-arm64-125/03-tar-copy.png) · [pane](windows-11-arm64-125/03-tar-copy-pane.png) | Same folders; "6 items, 16 bytes, 2 hidden", the check box under it |
| 04 | .tar.gz through the copy | [window](windows-server-2025-x64-125/04-tar-gz-copy.png) · [pane](windows-server-2025-x64-125/04-tar-gz-copy-pane.png) | [window](windows-11-arm64-125/04-tar-gz-copy.png) · [pane](windows-11-arm64-125/04-tar-gz-copy-pane.png) | "6 items, 16 bytes, 2 hidden" on its own line, the check box under it |
| 05 | 7z through the copy | [window](windows-server-2025-x64-125/05-7z-copy.png) · [pane](windows-server-2025-x64-125/05-7z-copy-pane.png) | [window](windows-11-arm64-125/05-7z-copy.png) · [pane](windows-11-arm64-125/05-7z-copy-pane.png) | Docs, Empty, Blank.txt, README.txt; "5 items, 60 bytes" and the check box on one line |
| 06 | RAR through the copy | [window](windows-server-2025-x64-125/06-rar-copy.png) · [pane](windows-server-2025-x64-125/06-rar-copy-pane.png) | [window](windows-11-arm64-125/06-rar-copy.png) · [pane](windows-11-arm64-125/06-rar-copy-pane.png) | Field Notes; "7 items, 2.24 KB" and the check box on one line |
| 07 | TAR over the 256 MiB copy limit | [window](windows-server-2025-x64-125/07-tar-over-copy-limit.png) · [pane](windows-server-2025-x64-125/07-tar-over-copy-limit-pane.png) | [window](windows-11-arm64-125/07-tar-over-copy-limit.png) · [pane](windows-11-arm64-125/07-tar-over-copy-limit-pane.png) | "This archive is too large to preview"; "Explorer previews RAR, 7z and TAR archives up to 256 MB. This one is 256 MB (268,435,457 bytes). Open it in ArcForge to browse it." |
| 08 | RAR with encrypted headers | [window](windows-server-2025-x64-125/08-rar-password.png) · [pane](windows-server-2025-x64-125/08-rar-password-pane.png) | [window](windows-11-arm64-125/08-rar-password.png) · [pane](windows-11-arm64-125/08-rar-password-pane.png) | "This archive is protected by a password"; how to enter one in ArcForge |
| 09 | ZIP with an encrypted entry | [window](windows-server-2025-x64-125/09-zip-encrypted-entry.png) · [pane](windows-server-2025-x64-125/09-zip-encrypted-entry-pane.png) | [window](windows-11-arm64-125/09-zip-encrypted-entry.png) · [pane](windows-11-arm64-125/09-zip-encrypted-entry-pane.png) | "2 items, 27 bytes, 1 encrypted", the check box under it |
| 10 | Empty ZIP | [window](windows-server-2025-x64-125/10-empty.png) · [pane](windows-server-2025-x64-125/10-empty-pane.png) | [window](windows-11-arm64-125/10-empty.png) · [pane](windows-11-arm64-125/10-empty-pane.png) | "This archive is empty"; "0 items, 0 bytes" |
| 11 | Damaged ZIP | [window](windows-server-2025-x64-125/11-damaged.png) · [pane](windows-server-2025-x64-125/11-damaged-pane.png) | [window](windows-11-arm64-125/11-damaged.png) · [pane](windows-11-arm64-125/11-damaged-pane.png) | "This archive is damaged and can't be read"; "Invalid archive: invalid Zip archive: No CDFH found." |
| 12 | Not an archive | [window](windows-server-2025-x64-125/12-not-an-archive.png) · [pane](windows-server-2025-x64-125/12-not-an-archive-pane.png) | [window](windows-11-arm64-125/12-not-an-archive.png) · [pane](windows-11-arm64-125/12-not-an-archive-pane.png) | "ArcForge can't preview this file"; "Unsupported archive operation: no registered provider recognized this archive." |
| 13 | Over the entry limit | [window](windows-server-2025-x64-125/13-too-many-entries.png) · [pane](windows-server-2025-x64-125/13-too-many-entries-pane.png) | [window](windows-11-arm64-125/13-too-many-entries.png) · [pane](windows-11-arm64-125/13-too-many-entries-pane.png) | "This archive is too large to preview"; "It has more entries or data than a preview reads. Open it in ArcForge to browse it." |
| 14 | 50,010 entries | [window](windows-server-2025-x64-125/14-many-entries.png) · [pane](windows-server-2025-x64-125/14-many-entries-pane.png) | [window](windows-11-arm64-125/14-many-entries.png) · [pane](windows-11-arm64-125/14-many-entries-pane.png) | Folder 00 to Folder 09; "50,010 items, 0 bytes" |
| 15 | Before the keyboard steps | [window](windows-server-2025-x64-125/15-keyboard-start.png) · [pane](windows-server-2025-x64-125/15-keyboard-start-pane.png) | [window](windows-11-arm64-125/15-keyboard-start.png) · [pane](windows-11-arm64-125/15-keyboard-start-pane.png) | The ZIP outline |
| 16 | After Home, Down, Right | [window](windows-server-2025-x64-125/16-keyboard-expanded.png) · [pane](windows-server-2025-x64-125/16-keyboard-expanded-pane.png) | [window](windows-11-arm64-125/16-keyboard-expanded.png) · [pane](windows-11-arm64-125/16-keyboard-expanded-pane.png) | Trip Photos expanded and focused |
| 17 | Show hidden items | [window](windows-server-2025-x64-125/17-hidden-items-shown.png) · [pane](windows-server-2025-x64-125/17-hidden-items-shown-pane.png) | [window](windows-11-arm64-125/17-hidden-items-shown.png) · [pane](windows-11-arm64-125/17-hidden-items-shown-pane.png) | .private and \_\_MACOSX shown; "11 items, 43 bytes" |
| 18 | Window at 900 × 560 | [window](windows-server-2025-x64-125/18-resized-900x560.png) · [pane](windows-server-2025-x64-125/18-resized-900x560-pane.png) | [window](windows-11-arm64-125/18-resized-900x560.png) · [pane](windows-11-arm64-125/18-resized-900x560-pane.png) | Pane 342 × 350 |
| 19 | Window back at 992 × 676 | [window](windows-server-2025-x64-125/19-resized-992x676.png) · [pane](windows-server-2025-x64-125/19-resized-992x676-pane.png) | [window](windows-11-arm64-125/19-resized-992x676.png) · [pane](windows-11-arm64-125/19-resized-992x676-pane.png) | Pane 342 × 466 |
| 20 | After 37 quick selections | [window](windows-server-2025-x64-125/20-after-quick-selection.png) · [pane](windows-server-2025-x64-125/20-after-quick-selection-pane.png) | [window](windows-11-arm64-125/20-after-quick-selection.png) · [pane](windows-11-arm64-125/20-after-quick-selection-pane.png) | The RAR selected last, its outline shown |
| 21 | Dark mode for apps | [window](windows-server-2025-x64-125/21-dark.png) · [pane](windows-server-2025-x64-125/21-dark-pane.png) | [window](windows-11-arm64-125/21-dark.png) · [pane](windows-11-arm64-125/21-dark-pane.png) | Dark list colors |
| 22 | High contrast | [window](windows-server-2025-x64-125/22-high-contrast.png) · [pane](windows-server-2025-x64-125/22-high-contrast-pane.png) | [window](windows-11-arm64-125/22-high-contrast.png) · [pane](windows-11-arm64-125/22-high-contrast-pane.png) | System contrast colors |
| 23 | `Changing.tar` overwritten while the copy runs | [window](windows-server-2025-x64-125/23-changed-while-copying.png) · [pane](windows-server-2025-x64-125/23-changed-while-copying-pane.png) | [window](windows-11-arm64-125/23-changed-while-copying.png) · [pane](windows-11-arm64-125/23-changed-while-copying-pane.png) | Explorer gave way to the writer and previewed the file again: version 2, "12 items, 120 MB"; with the scroll bar, Date modified shows the date alone |
| 24 | `Changing.tar` again, after `Empty.zip` | [window](windows-server-2025-x64-125/24-changed-file-again.png) · [pane](windows-server-2025-x64-125/24-changed-file-again-pane.png) | [window](windows-11-arm64-125/24-changed-file-again.png) · [pane](windows-11-arm64-125/24-changed-file-again-pane.png) | Version 2, the date alone |
| 25 | `Changing.tar` open for writing before it is selected | [window](windows-server-2025-x64-125/25-changed-with-writer-open-no-preview.png) | [window](windows-11-arm64-125/25-changed-with-writer-open-no-preview.png) | Explorer's own "This file can't be previewed."; the handler is not called, so there is no pane file |
| 26 | In-process host, written beside the copy | [window](windows-server-2025-x64-125/26-changed-in-process.png) · [pane](windows-server-2025-x64-125/26-changed-in-process-pane.png) | [window](windows-11-arm64-125/26-changed-in-process.png) · [pane](windows-11-arm64-125/26-changed-in-process-pane.png) | "The file changed while it was being read" and "Select it again to see its current contents." |
| 27 | In-process host, a new preview of the same file | [window](windows-server-2025-x64-125/27-changed-in-process-again.png) · [pane](windows-server-2025-x64-125/27-changed-in-process-again-pane.png) | [window](windows-11-arm64-125/27-changed-in-process-again.png) · [pane](windows-11-arm64-125/27-changed-in-process-again-pane.png) | Version 2 |

In scenes 23 and 24 the 12 rows at 37 px need a vertical scroll bar, which leaves the list 321 px. Name is at its 120 px minimum, and Date modified gets 118 px, the width its title needs, too narrow for "1/2/2024 3:04 AM". So every row shows the date alone in the short date format, "1/2/2024" on x64 and "1/1/2024" on ARM64, and no date is cut (`dateForm` is "date" and `cutCells` is empty in the reports). The previous run showed "1/2/2024 3:04 …" there. At 100% there is no scroll bar, and the dates show with their times. The names read "Version …" at both scales.

The check box's focus rectangle and access key underline differ between runs and systems: at 125% the x64 frames of scenes 17 to 19 show them and the ARM64 frames do not, the other way round from the previous run. Windows shows these keyboard cues after keyboard input and hides them after mouse input, and the check's keys and UI Automation toggles leave them in either state.


## The shared corpus and the installed handler

Run [48713259852](https://github.com/stokaro/arcforge/actions/runs/48713259852) repeated the check with the product at `2154c421` on the same two systems at 100%, with the 20 archives of the [shared corpus](../../../docs/native-preview-model.md#one-corpus-for-both-hosts) (#99) added. For each archive it compares every name, the summary and the message in the pane with the corpus: 20 of 20 matched on both, in [report.json for x64](windows-server-2025-x64/corpus/report.json) and [for ARM64](windows-11-arm64/corpus/report.json). The scenes above passed again. Only the new captures are stored here.

| Scene | x64 | ARM64 |
| --- | --- | --- |
| Folders two levels deep, all open | [window](windows-server-2025-x64/corpus/nested.png), [pane](windows-server-2025-x64/corpus/nested-pane.png) | [window](windows-11-arm64/corpus/nested.png), [pane](windows-11-arm64/corpus/nested-pane.png) |
| Names in several scripts, two spellings of one name | [window](windows-server-2025-x64/corpus/unicode-names.png), [pane](windows-server-2025-x64/corpus/unicode-names-pane.png) | [window](windows-11-arm64/corpus/unicode-names.png), [pane](windows-11-arm64/corpus/unicode-names-pane.png) |
| Names that are not valid paths | [window](windows-server-2025-x64/corpus/invalid-names.png), [pane](windows-server-2025-x64/corpus/invalid-names-pane.png) | [window](windows-11-arm64/corpus/invalid-names.png), [pane](windows-11-arm64/corpus/invalid-names-pane.png) |
| After 82 selections in 8.6 s | [window](windows-server-2025-x64/corpus/after-quick-selection.png), [pane](windows-server-2025-x64/corpus/after-quick-selection-pane.png) | [window](windows-11-arm64/corpus/after-quick-selection.png), [pane](windows-11-arm64/corpus/after-quick-selection-pane.png) |

Run [48724604334](https://github.com/stokaro/arcforge/actions/runs/48724604334) installed ArcForge from its MSI package (#98), with the product at `db3d40e7`, and previewed archives with the handler that the package registered. `report.json` in each folder names the DLL that `prevhost.exe` had loaded.

| Scene | x64, for the user | x64, for all users | ARM64, for the user | ARM64, for all users |
| --- | --- | --- | --- | --- |
| 7z | [window](windows-server-2025-x64/installed-for-user/02-installed-7z.png) | [window](windows-server-2025-x64/installed-for-machine/02-installed-7z.png) | [window](windows-11-arm64/installed-for-user/02-installed-7z.png) | [window](windows-11-arm64/installed-for-machine/02-installed-7z.png) |
| RAR | [window](windows-server-2025-x64/installed-for-user/03-installed-rar.png) | [window](windows-server-2025-x64/installed-for-machine/03-installed-rar.png) | [window](windows-11-arm64/installed-for-user/03-installed-rar.png) | [window](windows-11-arm64/installed-for-machine/03-installed-rar.png) |
| ZIP | [window](windows-server-2025-x64/installed-for-user/04-installed-zip.png) | [window](windows-server-2025-x64/installed-for-machine/04-installed-zip.png) | [window](windows-11-arm64/installed-for-user/04-installed-zip.png) | [window](windows-11-arm64/installed-for-machine/04-installed-zip.png) |
| The ZIP stays shown while an upgrade replaces the DLL | [window](windows-server-2025-x64/installed-for-user/05-after-the-upgrade.png) | – | [window](windows-11-arm64/installed-for-user/05-after-the-upgrade.png) | – |
| 7z after the upgrade | [window](windows-server-2025-x64/installed-for-user/06-upgraded-7z.png) | – | [window](windows-11-arm64/installed-for-user/06-upgraded-7z.png) | – |

The archives keep the icon and the type name that Windows gives them, here Compressed Archive Folder and Compressed (zipped) Folder: ArcForge adds itself to Open with and leaves the types that Windows opens alone ([#748](https://github.com/stokaro/arcforge/issues/748)).

## Measurements

| | 100% | 125% |
| --- | --- | --- |
| Row pitch, Explorer's details view | 28 px | 37 px |
| Row pitch, preview | 28 px | 37 px |
| Message font (Segoe UI) | `lfHeight` −12, text height 15 px | `lfHeight` −15, text height 20 px |
| Columns, ZIP outline (scene 02) | Name 130, Date modified 106, Size 38: 274 px in a 274 px list | Name 156, Date modified 136, Size 50: 342 px in a 342 px list |
| Columns, RAR outline (scene 06) | x64 "11/29/2026 11:00 AM": Name 112, Date modified 124, Size 38. ARM64 "11/29/2026 3:00 AM": 118, 118, 38 | x64: 132, 160, 50. ARM64: 140, 152, 50 |
| Columns, no dates (scenes 05 and 14) | Name 143, Date modified 93 (its title), Size 38 | Name 172, Date modified 120, Size 50 |
| Columns, 12 TAR rows (scenes 23 and 24) | x64: Name 104, Date modified 106, Size 64, date and time, in a 274 px list. ARM64: 105, 105, 64 | Both: Name 120 (its minimum), Date modified 118 (its title), Size 83, the date alone, in a 321 px list beside the scroll bar |
| Summary and check box | one line when both fit; otherwise the check box under the summary | the same |

Both pitches come from UI Automation: the distance between the first two rows of Explorer's `UIItemsView` and of the preview's list (`rowPitch` in each report). The check fails when they differ. Explorer's row is not 28 px scaled: at 125% it is 37 px, not 35. Both measured heights equal the message font's height plus 6 and 7 px, each scaled and rounded, which is the rule the handler uses. Other scales were not measured: the 1024 × 768 runner display offers only 100% and 125%.

## Other checks in the reports

Both reports at each scale record the following:

- `prevhost.exe` ran at low integrity in the native architecture and loaded the DLL from the registered path.
- The handler also works in process: `Vacation Photos.zip` and `Solid.7z` were read through `IInitializeWithStream`.
- Keyboard: Right expands and moves to the first child, Left returns and collapses, `*` expands everything below, and Enter collapses.
- The hidden-items check box toggles through UI Automation and back.
- Each resize keeps 7 rows.
- 37 selections in 4.2 to 4.3 s ended with the last file's outline, in the same `prevhost.exe` process.
- Dark mode and high contrast were each turned on and then restored.
- The `LocalLow\ArcForge\preview-sessions` folder was empty while the copies ran and at the end, and the user's temporary sessions did not change.
- No crash events.
- `Changing.tar`, scene 23: the check waited until the handler's copy held a quarter of the file (32.3 to 33.4 MB of 125.8 MB), then opened the file for writing. The first attempt failed with a sharing violation. Right after it the handler's window and its copy were gone, so Explorer had unloaded the handler, and the next attempt, 24 to 25 ms after the first began, succeeded. Explorer then previewed the file again and the pane listed version 2. The copy folder was empty afterward. Scene 24 showed version 2 again after `Empty.zip`.
- Scene 25: with the file open for writing, Explorer did not call the handler. No copy was made, and UI Automation read Explorer's text "This file can't be previewed.".
- Scenes 26 and 27: the in-process host opens the file with `SHCreateStreamOnFileEx` and `STGM_SHARE_DENY_NONE`. Once the copy held 31.7 to 31.9 MB, another thread overwrote the file with version 2 while the copy went on. The file's last write time had already moved after the first MiB was written, before the writer closed the file. The preview showed the changed state, with "Select it again to see its current contents." as its body, and the copy was removed. A new preview of the same file listed version 2's 12 parts.
- The `Changing.tar` files were removed.
- `regsvr32` register, register again, unregister and unregister again all exited 0, and no ArcForge registry value remained.
- In every scene with an outline, the columns fit the list (`columnsFit`), and the summary does not overlap the check box (`summaryClearOfCheckBox`).
- In every scene with an outline, and after the keyboard and hidden-item steps, the check reads each row's date and size from the list and has the list measure the text in its own font (`widestCells`). No cell is cut (`cutCells` is empty). A cut cell beside a Name column wider than its minimum would be an error. The check also records which form Date modified uses (`dateForm`): the date and time in every row, or the date alone in every row. A mix of the two, or a cut date that still shows its time, would be an error.

Explorer's lookup records `.zip` under the ProgID `CompressedFolder` and `.7z`, `.rar`, `.tar` and `.gz` under `ArchiveFolder`, neither with a preview handler. The per-user `SystemFileAssociations` key is the one Explorer used.

## Design review

- **Typography:** Segoe UI at 9 pt, the system message font, the same face and size as Explorer's items view, at both scales. Text is crisp at 96 and 120 DPI.
- **Header:** Explorer's ItemsView header style, with the sort arrow above the Name label as in Explorer.
- **Icons:** the Shell's own small icons for folders and files, the same artwork and size as in Explorer's list beside the pane: the folder art is 16 × 13 px at 100% and 18 × 14 px at 125% in both. Each icon is centered in its row, with no part of a neighboring icon.
- **Rows:** as tall as Explorer's details view beside the pane, 28 px at 100% and 37 px at 125%, measured through UI Automation on both systems. The expand glyphs are centered in the same row height.
- **Proportions:** the columns follow the rows that show. Size and Date modified are as wide as their widest text in those rows or their title, measured in the list's font, and Name takes the rest. In the 274 px pane the ZIP's dates take 106 px and Name 130 px. The RAR's "11/29/2026 11:00 AM" takes 124 px, so it shows in full where the previous run cut it, and an archive without dates leaves Date modified as wide as its title. The check measures every date and size cell in the list's own font and found none cut. Below Name's minimum of 96 px (120 px at 125%) Date modified gives way. It first drops the time in every row and shows the user's short date alone, as the column's form, chosen from its widest date. Only when the date alone does not fit do the dates end in an ellipsis, down to 72 px, and after that the list scrolls sideways. Scenes 23 and 24 at 125% reach the first step: the scroll bar leaves 321 px, and every date reads "1/2/2024" in full. The title stays whole, as at every width above the 72 px floor; cutting it to the date's width would give Name about 40 px more. Expanding, collapsing and toggling hidden items fit the columns again; a column the user sizes stops the fit. Names still give way first: in scene 16 the two `readme.txt` rows two levels down read "readme.…" at both scales, with their full names in the list's label tips.
- **Status line:** the summary on the left and the check box on the right when both fit, as "7 items, 2.24 KB" (scene 06), "5 items, 60 bytes" (scene 05) and "50,010 items, 0 bytes" (scene 14). A longer summary, such as "7 items, 26 bytes, 4 hidden" (scene 02) or "6 items, 16 bytes, 2 hidden" (scene 04), keeps its full text on its own line with the check box under it. Nothing is cut.
- **Messages:** a semibold title and a plain body in the secondary text color, centered and wrapped, as Explorer's own empty states. A file that changed while it was read says "The file changed while it was being read" and "Select it again to see its current contents." (scene 26). The core's own wording, "Archive source changed; reopen it before continuing.", used to come first and is no longer shown. The limit (scene 07) reads in plain words with the copy limit and the archive's size, "Explorer previews RAR, 7z and TAR archives up to 256 MB. This one is 256 MB (268,435,457 bytes)." The core's diagnostic is shown only for the damaged ZIP and the file that is not an archive (scenes 11 and 12), not for the limits (07, 13) or the password (08).
- **Dark mode:** background #191919, white text, and Explorer's dark list, header and scroll bar styles. The view draws the check box label because Common Controls draws it black.
- **High contrast:** system colors throughout, with the system's scroll bars and selection.
- The preview pane has no toolbar or inspector. Explorer's command bar belongs to the host.

## Not verified

- On the ARM64 runner the OOBE window keeps the foreground, so the keyboard steps there are `WM_KEYDOWN` messages posted to the list. Real keyboard focus and input were exercised on x64 only.
- Consumer Windows 11 x64 and Windows 10 were not tested. Neither were scales above 125%, a scale set before sign-in (here Explorer was already running when it changed), Explorer's Compact view, or several monitors with different scales.
- A change in Explorer was tested with an overwrite of the same length. Appending, truncating and replacing the file by a rename were not tested. Each needs write or delete access to the file, and only write access was tried against Explorer's stream. A change that keeps the length and puts the old last write time back is not detected (crate README, Limitations) and was not tested.
- The changed state was captured in the check's own host, not in Explorer, because Explorer lets no writer in while its stream is open. In [48100174231](https://github.com/stokaro/arcforge/actions/runs/48100174231) the writer did not try again after the sharing violation, and Explorer showed "This file can't be previewed because it is in use." for the rest of the 30 s wait.
- macOS and Linux do not apply: this is a Windows Explorer extension. The macOS Quick Look extension has its own evidence under #96.
- A volume set shows "This archive continues in other volumes", which no scene captures.

Earlier runs [48054246119](https://github.com/stokaro/arcforge/actions/runs/48054246119) and [48049861288](https://github.com/stokaro/arcforge/actions/runs/48049861288) captured the same scenes before the row, column, summary and message changes, with 19 px rows and the Size column off the pane's right edge. Run [48060980021](https://github.com/stokaro/arcforge/actions/runs/48060980021) had the new layout in a 299 px pane, with 35 px rows at 125% beside Explorer's 37 px; the row rule above fixed that. Run [48071792755](https://github.com/stokaro/arcforge/actions/runs/48071792755) sized Date modified from one sample date rather than the rows: an 11:00 AM date was cut in the RAR scene at 100%, and at 125% names were cut beside spare date width. Run [48078406158](https://github.com/stokaro/arcforge/actions/runs/48078406158) captured scenes 01 to 22 with the same rows, columns and text, before the changed-file scenes. Run [48105185977](https://github.com/stokaro/arcforge/actions/runs/48105185977) hosted the changing TAR in process with a message loop that ran every 15 ms. Each read of the copy waited for it, the preview ran out of time, and the pane showed "This archive is too large to preview" (crate README, Limitations). Run [48115052565](https://github.com/stokaro/arcforge/actions/runs/48115052565) captured every scene of this set before Date modified could drop the time: at 125% the dates of scenes 23 and 24 ended in an ellipsis, and scenes 04 and 05 still read "at least", from before the Quick Look extension (#96) split unknown sizes into original and packed sizes. Run [48175476466](https://github.com/stokaro/arcforge/actions/runs/48175476466) ran this source at 100% only, because the scale script did not yet accept its branch.
