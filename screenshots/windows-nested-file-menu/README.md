# Compact Windows File menus

The replay uses the clean packaged `efb7ee91d1b4cd9f718fdb9663dd56c39daea57a`
build from [native CI](https://github.com/stokaro/arcforge/actions/runs/47515358509).
The [ARM64 package](https://github.com/stokaro/arcforge/actions/runs/47515358509/artifacts/15931332245)
runs on Windows 11 in both ArcForge appearances. The
[x64 package](https://github.com/stokaro/arcforge/actions/runs/47515358509/artifacts/15930813772)
runs on Windows Server 2025 in ArcForge's light appearance. Each run uses
an isolated Win32 desktop and restores the runner's original desktop.
The client is 900 × 660 at 96 DPI. The original workspace images are
902 × 661 and include the system caption and popups. The 611 × 473 Save
image contains the native child window.

The fixture is the [shared compact menu archive](../linux-compact-file-menu/README.md#reproduce).
Make twelve byte-identical copies called `Recent-01.zip` through
`Recent-12.zip`. Open the first at startup and the others in order through
the owned Open dialog. In the compact workspace, press Ctrl+= fourteen
times. The replay verifies that the accessible Name header grows and that
the toolbar exposes More commands. The measured header grows from 27 to
64 physical pixels in all three runs. The native File menus and Save
dialog keep their Windows scale.

Open File with Alt+F, move to Open recent with the arrow keys, and open the
oldest item, `Recent-01.zip`, in the same workspace. Open
File → Export listing → Full archive → CSV. Both CSV and Text are visible
at the third menu level. The native Save dialog presents the listing
basename and a separate CSV file type. Press Escape and wait for ArcForge
to report cancellation. Reopen the menu and activate CSV with the pointer.
Accept the suggested name in the dialog.

All three runs returned focus to the archived document after Escape and
left no CSV. Pointer activation opened the same Save dialog. Saving wrote
`Recent-01 full archive listing.csv` with all fourteen entries in archive
order. The archive inputs stayed byte-identical.

| Scene | Capture |
| --- | --- |
| The oldest item has keyboard focus in Open recent | [Windows 11 ARM64 light](windows-11-arm64/light/01-oldest-recent.png) |
| The third menu level shows CSV and Text | [Windows 11 ARM64 dark](windows-11-arm64/dark/02-export-formats.png) |
| The native Save dialog shows the listing name and CSV file type | [Windows 11 ARM64 light](windows-11-arm64/light/03-native-save.png) |
| The workspace reports fourteen exported records | [Windows 11 ARM64 dark](windows-11-arm64/dark/04-export-completed.png) · [Windows Server 2025 x64 light](windows-server-2025-x64/light/04-export-completed.png) |

During an earlier run, the workspace regained foreground focus before it
processed cancellation. Opening File in that interval left its commands
disabled until the menu was reopened. The passing replay opens File
after the cancellation status appears. [Earlier run](https://github.com/stokaro/arcforge/actions/runs/47520557480)

[Replay results](replay.json) ·
[Original captures and desktop logs](https://github.com/stokaro/arcforge/actions/runs/47520761571) ·
[Replay driver](https://github.com/stokaro/arcforge/blob/c4df94d3/scripts/check_windows_nested_file_menu.ps1)
