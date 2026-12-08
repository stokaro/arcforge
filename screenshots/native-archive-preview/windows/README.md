# Archive preview in the File Explorer preview pane

ArcForge's preview handler (#97) shows an archive's folder hierarchy in File Explorer's preview pane. Explorer's preview host lends the selected file as a stream. The scenes show both ways the core reads such a stream (#646, #647): a ZIP read in place, and RAR, 7z, TAR and .tar.gz read from a private copy of at most 256 MiB. A TAR one byte over that limit is refused. The other scenes cover the remaining message states, keyboard use, hidden items, resizing, quick selection, dark mode and high contrast.

## Run and source

- Run: [48054246119](https://github.com/stokaro/arcforge/actions/runs/48054246119), jobs `Explorer preview x86_64-pc-windows-msvc` and `Explorer preview aarch64-pc-windows-msvc`, both successful.
- Source: branch commit `a2437689`. The run's commit `7b506854` adds only `.github/workflows/preview-handler-probe.yml` on top of it. That workflow is not part of the branch: it runs the same script that the native CI job will run. The later branch commits change documentation only.
- Toolchain: Rust 1.100.1, the pinned `Cargo.lock`.
- Each job first ran `cargo test --locked --target <target> -p arcforge-preview-windows`, 45 tests passed, including the registry tests. It then built `cargo build --locked --release --target <target> -p arcforge-preview-windows` and ran [`scripts/check_windows_preview_handler.ps1`](../../../scripts/check_windows_preview_handler.ps1) against the DLL.

| | x64 | ARM64 |
| --- | --- | --- |
| System | Windows Server 2025 Datacenter 24H2, build 26100.33828 | Windows 11 Enterprise 25H2, build 26200.9974. The registry's `ProductName` reads "Windows 10 Enterprise", as on every Windows 11 |
| Runner image | `win25-vs2026 20261129.326.1` | `win11-vs2026-arm64 20261127.230.1` |
| `arcforge_preview.dll` | 12,539,392 bytes, SHA-256 `43bd63cdd9affd51f0e481bf93ec0b76b19595dd935b1dc3db67e96daff5c054` | 10,917,888 bytes, SHA-256 `0f60bff6253b6bbfef077d92feee58cb63ca24a75be971506d66cb647878fcac` |
| Time zone | UTC | Pacific (UTC−8) |
| Report | [preview-handler.json](windows-server-2025-x64/preview-handler.json) | [preview-handler.json](windows-11-arm64/preview-handler.json) |

On both systems the display is 1024 × 768 at 96 DPI (100%), with a work area of 1024 × 720. The script places the Explorer window at 16, 16 with 992 × 688 pixels, and the DWM frame is 978 × 681. The preview window is 299 × 520 at screen position 701, 152, and it is per-monitor DPI aware (v2). Apps use the light theme except in scenes 21 and 22. Explorer shows the folder in Details view, and the preview pane is turned on with Alt+P.

## Fixtures

[`scripts/generate_preview_handler_fixtures.py`](../../../scripts/generate_preview_handler_fixtures.py) writes the archives on the runner:

- `Vacation Photos.zip`: the shared native-preview fixture, 963 bytes. Its TAR and .tar.gz copies hold the same scene.
- `Solid.7z` and `Field Notes.rar`: from the committed core fixtures.
- `Locked Headers.rar`: encrypted headers.
- `Encrypted.zip`: one entry flagged as encrypted.
- `Empty.zip`, `Damaged.zip` (no central directory) and `Not an Archive.7z` (text).
- `Many Entries.zip` (50,010 entries) and `Too Many Entries.zip` (100,010 entries, over the ZIP reader's limit).
- `Over the Copy Limit.tar`: 268,435,457 bytes.

The ZIP entries carry MS-DOS times, 2024-01-02 03:04:06, which the pane shows as stored. TAR and RAR times are UTC and are shown in the runner's time zone. So the TAR rows read 1/2/2024 3:04 AM on x64 and 1/1/2024 7:04 PM on ARM64. Explorer's own Date modified column shows when the script created the fixtures, so it differs between runs.

## Files

Every scene has two PNGs from one capture:

- `NN-scene.png` is the Explorer window with its DWM chrome: title bar, command bar, navigation pane, the items view and the preview pane. The script captures it with `PrintWindow` and `PW_RENDERFULLCONTENT`, cut to the DWM frame bounds. It is not a screen grab: on the ARM64 runner a topmost `Shell_OOBEProxy` window covers the screen, and the x64 run uses the same method.
- `NN-scene-pane.png` is the preview window's client area, cut from the same image. It contains no system chrome.

The PNGs are the run's artifact files, unchanged. The JSON reports were written with CRLF line endings, and the repository's attributes store them with LF.

## Readiness

The script selects each file through Explorer's Shell view: `SelectItem` with select, deselect others, ensure visible and focus. It then waits for all of these:

- a new `ArcForgeArchivePreview` window for this selection (a file already shown keeps its window);
- the window is visible and was read without error;
- it shows an outline with rows, or a message other than "Reading the archive…";
- the scene's own condition, an outline or a message.

After that it waits another 400 ms and captures. Every scene below settled this way on both systems. The rows, summary and message text it read matched between the two systems for every scene.

## Scenes

| | Scene | x64 | ARM64 | Shown |
| --- | --- | --- | --- | --- |
| 01 | First selection after Alt+P | [window](windows-server-2025-x64/01-first-selection.png) · [pane](windows-server-2025-x64/01-first-selection-pane.png) | [window](windows-11-arm64/01-first-selection.png) · [pane](windows-11-arm64/01-first-selection-pane.png) | `Vacation Photos.zip` outline |
| 02 | ZIP read in place | [window](windows-server-2025-x64/02-zip-read-in-place.png) · [pane](windows-server-2025-x64/02-zip-read-in-place-pane.png) | [window](windows-11-arm64/02-zip-read-in-place.png) · [pane](windows-11-arm64/02-zip-read-in-place-pane.png) | empty, Trip Photos, Readme.txt; "7 items, 26 bytes, 4 hidden" |
| 03 | TAR through the copy | [window](windows-server-2025-x64/03-tar-copy.png) · [pane](windows-server-2025-x64/03-tar-copy-pane.png) | [window](windows-11-arm64/03-tar-copy.png) · [pane](windows-11-arm64/03-tar-copy-pane.png) | Same folders; "6 items, 16 bytes, 2 hidden" |
| 04 | .tar.gz through the copy | [window](windows-server-2025-x64/04-tar-gz-copy.png) · [pane](windows-server-2025-x64/04-tar-gz-copy-pane.png) | [window](windows-11-arm64/04-tar-gz-copy.png) · [pane](windows-11-arm64/04-tar-gz-copy-pane.png) | "6 items, at least 16 bytes, 2 hidden", cut short (see Design review) |
| 05 | 7z through the copy | [window](windows-server-2025-x64/05-7z-copy.png) · [pane](windows-server-2025-x64/05-7z-copy-pane.png) | [window](windows-11-arm64/05-7z-copy.png) · [pane](windows-11-arm64/05-7z-copy-pane.png) | Docs, Empty, Blank.txt, README.txt; "5 items, at least 60 bytes" |
| 06 | RAR through the copy | [window](windows-server-2025-x64/06-rar-copy.png) · [pane](windows-server-2025-x64/06-rar-copy-pane.png) | [window](windows-11-arm64/06-rar-copy.png) · [pane](windows-11-arm64/06-rar-copy-pane.png) | Field Notes; "7 items, 2.24 KB" |
| 07 | TAR over the 256 MiB copy limit | [window](windows-server-2025-x64/07-tar-over-copy-limit.png) · [pane](windows-server-2025-x64/07-tar-over-copy-limit-pane.png) | [window](windows-11-arm64/07-tar-over-copy-limit.png) · [pane](windows-11-arm64/07-tar-over-copy-limit-pane.png) | "This archive is too large to preview.", with 268,435,457 and 268,435,456 bytes |
| 08 | RAR with encrypted headers | [window](windows-server-2025-x64/08-rar-password.png) · [pane](windows-server-2025-x64/08-rar-password-pane.png) | [window](windows-11-arm64/08-rar-password.png) · [pane](windows-11-arm64/08-rar-password-pane.png) | "This archive is protected by a password." |
| 09 | ZIP with an encrypted entry | [window](windows-server-2025-x64/09-zip-encrypted-entry.png) · [pane](windows-server-2025-x64/09-zip-encrypted-entry-pane.png) | [window](windows-11-arm64/09-zip-encrypted-entry.png) · [pane](windows-11-arm64/09-zip-encrypted-entry-pane.png) | "2 items, 27 bytes, 1 encrypted" |
| 10 | Empty ZIP | [window](windows-server-2025-x64/10-empty.png) · [pane](windows-server-2025-x64/10-empty-pane.png) | [window](windows-11-arm64/10-empty.png) · [pane](windows-11-arm64/10-empty-pane.png) | "This archive is empty." |
| 11 | Damaged ZIP | [window](windows-server-2025-x64/11-damaged.png) · [pane](windows-server-2025-x64/11-damaged-pane.png) | [window](windows-11-arm64/11-damaged.png) · [pane](windows-11-arm64/11-damaged-pane.png) | "This archive is damaged and can't be read." |
| 12 | Not an archive | [window](windows-server-2025-x64/12-not-an-archive.png) · [pane](windows-server-2025-x64/12-not-an-archive-pane.png) | [window](windows-11-arm64/12-not-an-archive.png) · [pane](windows-11-arm64/12-not-an-archive-pane.png) | "ArcForge can't preview this file." |
| 13 | Over the entry limit | [window](windows-server-2025-x64/13-too-many-entries.png) · [pane](windows-server-2025-x64/13-too-many-entries-pane.png) | [window](windows-11-arm64/13-too-many-entries.png) · [pane](windows-11-arm64/13-too-many-entries-pane.png) | "This archive is too large to preview." |
| 14 | 50,010 entries | [window](windows-server-2025-x64/14-many-entries.png) · [pane](windows-server-2025-x64/14-many-entries-pane.png) | [window](windows-11-arm64/14-many-entries.png) · [pane](windows-11-arm64/14-many-entries-pane.png) | Folder 00 to Folder 09; "50,010 items, 0 bytes" |
| 15 | Before the keyboard steps | [window](windows-server-2025-x64/15-keyboard-start.png) · [pane](windows-server-2025-x64/15-keyboard-start-pane.png) | [window](windows-11-arm64/15-keyboard-start.png) · [pane](windows-11-arm64/15-keyboard-start-pane.png) | The ZIP outline |
| 16 | After Home, Down, Right | [window](windows-server-2025-x64/16-keyboard-expanded.png) · [pane](windows-server-2025-x64/16-keyboard-expanded-pane.png) | [window](windows-11-arm64/16-keyboard-expanded.png) · [pane](windows-11-arm64/16-keyboard-expanded-pane.png) | Trip Photos expanded and focused |
| 17 | Show hidden items | [window](windows-server-2025-x64/17-hidden-items-shown.png) · [pane](windows-server-2025-x64/17-hidden-items-shown-pane.png) | [window](windows-11-arm64/17-hidden-items-shown.png) · [pane](windows-11-arm64/17-hidden-items-shown-pane.png) | .private and \_\_MACOSX shown; "11 items, 43 bytes" |
| 18 | Window at 900 × 560 | [window](windows-server-2025-x64/18-resized-900x560.png) · [pane](windows-server-2025-x64/18-resized-900x560-pane.png) | [window](windows-11-arm64/18-resized-900x560.png) · [pane](windows-11-arm64/18-resized-900x560-pane.png) | Pane 299 × 392 |
| 19 | Window back at 992 × 688 | [window](windows-server-2025-x64/19-resized-992x688.png) · [pane](windows-server-2025-x64/19-resized-992x688-pane.png) | [window](windows-11-arm64/19-resized-992x688.png) · [pane](windows-11-arm64/19-resized-992x688-pane.png) | Pane 299 × 520 |
| 20 | After 37 quick selections | [window](windows-server-2025-x64/20-after-quick-selection.png) · [pane](windows-server-2025-x64/20-after-quick-selection-pane.png) | [window](windows-11-arm64/20-after-quick-selection.png) · [pane](windows-11-arm64/20-after-quick-selection-pane.png) | The RAR selected last, its outline shown |
| 21 | Dark mode for apps | [window](windows-server-2025-x64/21-dark.png) · [pane](windows-server-2025-x64/21-dark-pane.png) | [window](windows-11-arm64/21-dark.png) · [pane](windows-11-arm64/21-dark-pane.png) | Dark list colors |
| 22 | High contrast | [window](windows-server-2025-x64/22-high-contrast.png) · [pane](windows-server-2025-x64/22-high-contrast-pane.png) | [window](windows-11-arm64/22-high-contrast.png) · [pane](windows-11-arm64/22-high-contrast-pane.png) | System contrast colors |

Scene 18's window capture is 886 × 553 and scene 19's is 992 × 688. The DWM frame bounds after a resize are what the script cut to.

## Other checks in the reports

Both reports record the following:

- `prevhost.exe` ran at low integrity in the native architecture and loaded the DLL from the registered path.
- The handler also works in process: `Vacation Photos.zip` and `Solid.7z` were read through `IInitializeWithStream`.
- Keyboard: Right expands and moves to the first child, Left returns and collapses, `*` expands everything below, and Enter collapses.
- The hidden-items check box toggles through UI Automation and back.
- Each resize keeps 7 rows.
- 37 selections in about 4.2 s ended with the last file's outline, in the same `prevhost.exe` process.
- Dark mode and high contrast were each turned on and then restored.
- The `LocalLow\ArcForge\preview-sessions` folder was empty while the copies ran and at the end, and the user's temporary sessions did not change.
- No crash events.
- `regsvr32` register, register again, unregister and unregister again all exited 0, and no ArcForge registry value remained.

Explorer's lookup records `.zip` under the ProgID `CompressedFolder` and `.7z`, `.rar`, `.tar` and `.gz` under `ArchiveFolder`, neither with a preview handler. The per-user `SystemFileAssociations` key is the one Explorer used.

## Design review

- **Typography:** Segoe UI at 9 pt, the system message font, the same face and size as Explorer's items view. Text is crisp at 96 DPI.
- **Header:** Explorer's ItemsView header style, with the sort arrow above the Name label as in Explorer.
- **Icons:** the Shell's own small icons for folders and files, the same artwork as the items view.
- **Rows:** 19 px apart, against 28 px in Explorer's details view beside the pane (both measured through UI Automation and recorded in `rowPitch`). This is an open gap; the [handler's README](../../../crates/preview-windows/README.md#limitations) explains why it stays and what closing it needs. An attempt with taller glyph images ([run 48052481082](https://github.com/stokaro/arcforge/actions/runs/48052481082)) matched the pitch, but it drew parts of neighboring system icons and was not kept.
- **Proportions:** in the 299 px pane, Name (120 px) and Date modified (135 px) fill the width. The right-aligned Size column starts at 255 px, so only the first pixel of "1 KB" shows at the right edge: the colored dot on file rows in the pane captures. The list scrolls horizontally. This is an open gap.
- **Status line:** the summary is on the left and the check box on the right. With the .tar.gz the summary "6 items, at least 16 bytes, 2 hidden" is cut to "6 items, at least 16 bytes, 2 …" beside the check box (scene 04). This is an open gap.
- **Messages:** centered, wrapped in the system font, with the diagnostic as a sentence below the title (scenes 07, 08, 11 to 13).
- **Dark mode:** background #191919, white text, and Explorer's dark list, header and scroll bar styles. The view draws the check box label because Common Controls draws it black.
- **High contrast:** system colors throughout, with the system's scroll bars and selection.
- The preview pane has no toolbar or inspector. Explorer's command bar belongs to the host.

## Not verified

- On the ARM64 runner the OOBE window keeps the foreground, so the keyboard steps there are `WM_KEYDOWN` messages posted to the list. Real keyboard focus and input were exercised on x64 only.
- Consumer Windows 11 x64 and Windows 10 were not tested. Neither were DPI other than 96, Explorer's Compact view, or several monitors.
- macOS and Linux do not apply: this is a Windows Explorer extension. The macOS Quick Look extension has its own evidence under #96.

Earlier run [48049861288](https://github.com/stokaro/arcforge/actions/runs/48049861288) captured the same scenes before the review fixes in `bd34547a`, `ffcd6f1e` and `9877b784`.
