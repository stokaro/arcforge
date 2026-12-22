# Open an archive as a folder on Windows

The same archive stays open in ArcForge while Explorer and other programs
read files through a temporary, read-only Cloud Files folder. Close the
folder independently from the archive.

## Windows 11 on ARM64

[![A folder, checklist and Pangolin thumbnail in Explorer](windows-11-arm64/01-explorer.png)](windows-11-arm64/01-explorer.png)

| Scene | What to check |
| --- | --- |
| [01 · Explorer](windows-11-arm64/01-explorer.png) | Three top-level items. The PNG thumbnail shows the orange pangolin, and the breadcrumb ends in Field Guide.zip. |
| [02 · ArcForge](windows-11-arm64/02-arcforge.png) | The archive stays editable. The status identifies the read-only folder. All five columns, toolbar and Inspector fit. |
| [03 · Another program](windows-11-arm64/03-file-dialog.png) | Python/Tk's system Open panel selects the checklist. The client reads and compares its bytes. |
| [04 · Search](windows-11-arm64/04-search.png) | Searching this folder for `checklist` returns the document at the projected path. |
| [05 · Close folder](windows-11-arm64/05-folder-menu.png) | File → Archive folders → Field Guide.zip offers Open folder and Close folder. The capture includes the full native submenus and the last File item. Closing removes the folder while the app stays open. |
| [06 · Installed command](windows-11-arm64/06-msi-folder.png) | The classic MSI command on a ZIP with an accented name and leading dash opens Explorer on the member with a Cyrillic name. |
| [07 · Large folder opens](windows-11-arm64/07-listing-progress.png) | An archive with 30,000 files in one folder. The status row counts the entries and offers Stop. The list and the Inspector stay visible. |
| [08 · Large folder in Explorer](windows-11-arm64/08-large-folder.png) | Explorer opens after the last entry and shows 30,000 items. |
| [09 · Late file](windows-11-arm64/09-late-file.png) | Explorer copies a small file that lies behind 768 MB in a TAR.GZ. Its own copy window offers Cancel while ArcForge decodes. |

## Windows Server 2025 on x64

[Explorer](server-2025-x64/01-explorer.png) lists the same three items. This
desktop shows a small file icon for the PNG. The separate Windows PNG
handler check obtained the thumbnail from the projected data on both
architectures. The [installed command](server-2025-x64/06-msi-folder.png)
shows the same member in Explorer. The [opening of a large
folder](server-2025-x64/07-listing-progress.png), the [folder in
Explorer](server-2025-x64/08-large-folder.png) and the [copy of a late
file](server-2025-x64/09-late-file.png) match the ARM64 scenes.

## Capture and replay

All images are the original PNGs with native frames in the light theme.
The hosted desktops ran Windows 11 Enterprise 10.0.26200 ARM64 and
Windows Server 2025 Datacenter 10.0.26100 x64. Windows 10 22H2 on either
architecture and Windows 11 on x64 remain unverified. These Windows shell
commands have no corresponding macOS or Linux surface. See the separate
[Linux archive folder gallery](../linux-archive-folder/README.md).

1. Scenes 01–05 came from the interactive desktop step of
   [run 50912948952](https://github.com/stokaro/arcforge/actions/runs/50912948952)
   at `1f423f0bf61948f7f3d37c03ba9145a522efee92`, without local edits.
   Use [the hosted workflow](../../.github/workflows/probe-windows-folders.yml)
   on a disposable desktop with a fresh profile. Build with
   `cargo build --locked --target $env:TARGET -p arcforge` and the CI OpenGL
   renderer. The [desktop script](../../scripts/check_windows_archive_folder_ui.ps1)
   creates Field Guide.zip from the 512 px application icon, a 26-byte
   checklist and an empty Maps folder. Run `arcforge --open-as-folder -- "Field Guide.zip"`,
   open the other client's dialog, search in Explorer, then close through the File menu.
   The script checks the source hash and folder removal. It captures the actual
   screen at 1920 × 1080, 96 DPI, 100%. The window rectangles are 1380 × 960,
   the dialog 940 × 640 and the menu union 1380 × 976. A narrow strip of desktop
   can show through the native resize border. Labels and menu focus remain visible.
2. Scene 06 on each target came from the installed MSI check in
   [run 50899268630](https://github.com/stokaro/arcforge/actions/runs/50899268630)
   at `046d9d900b7a43ed54e34935ac8d1c00a08a2cf7`. The [MSI replay](../../scripts/check_windows_msi.ps1)
   copies its fixture to `-Second open café.zip`, invokes the installed
   **Open as folder with ArcForge** verb, reads the member, checks the
   original and verifies shutdown before removal. These are the 800 × 600
   `05f-explorer-folder.png` frames from PrintWindow with PW_RENDERFULLCONTENT.
   The installer report records the window size but does not measure DPI.
3. Scenes 07–09 came from [run 51099339584](https://github.com/stokaro/arcforge/actions/runs/51099339584)
   at `05d5c70f1d29b1786305da6cec4cd53e0cfe0d91`, on the same systems, screen
   and window size. The [progress script](../../scripts/check_windows_archive_folder_progress.ps1)
   makes Survey.zip and Expedition.tar.gz, opens both and drives Explorer.
   The test build is not optimized. On ARM64 and x64 the first entries appeared
   after 9.7 and 5.7 s and Explorer after 32 and 27 s. While the late file was
   on its way, another file of the same archive opened within 0.02 s.

## Separate checks for a standard user and for the optional command

The screenshots above came from the interactive runner account. The
[Windows 11 Enterprise ARM64](https://github.com/stokaro/arcforge/actions/runs/50924442368/job/157200959313)
and [Windows Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/50924442368/job/157200958878)
replays at `51b365036d7f0f24bb66f838b5a1ebe83bdac649` checked two independent paths.

- A standard account opened the folder, read its listing and obtained a
  thumbnail through the Windows PNG handler. Windows Storage Search found
  `Welcome.txt` once and `Absent.txt` zero times. A separate application's
  file dialog selected the member and the client verified its contents.
- On the disposable runner, the [registered command](../../scripts/check_windows_folder_command.ps1)
  took a real Shell item and opened Explorer. The client verified the file
  contents. The system reported a ProgID and command line for each of
  `.zip`, `.7z` and `.tar` before registration, during activation and after
  removal. All six values stayed unchanged. The replay removed its identity
  package and temporary certificate.

COM activation does not establish menu placement. Windows 10 and Windows 11
x64 remain unverified. The Server run is separate x64 coverage.
