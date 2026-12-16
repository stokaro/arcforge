# Rename the open archive on native desktops

A clean package built from `2c57d9c6ebb686ae73f7a8b612accb85abf8bd34`
opened the system Save chooser through **File → Rename Archive** in each replay.
The initial filename matched the current ZIP. Escape returned keyboard focus
to the existing archive surface and left the original path in place. Entering
`Renamed Archive.zip` and confirming updated the title of that same surface.
The ZIP's bytes and its `KeepMarker.txt` row survived the rename.

The fixture was a fresh synthetic `Rename Source.zip` with a single text
entry. Each replay used an isolated portable profile and a vacant destination.
These are original composed desktop frames including the system chooser or
the workspace's window decorations. On Wayland the 1180 × 680 logical-point workspace
was used at both display scales. On GNOME the GTK portal chooser stayed light
in both application appearances. Plasma's KDE portal chooser followed the
desktop appearance.

| Desktop | Capture scale and canvas | Light | Dark | Replay |
| --- | --- | --- | --- | --- |
| GNOME Shell 46.0, Ubuntu 24.04.5 ARM64 | 200%, 3000 × 1940 px | [Chooser](gnome/light/01-rename-picker.png) · [Renamed archive](gnome/light/04-renamed-archive.png) · [Report](gnome/light/replay.json) | [Chooser](gnome/dark/01-rename-picker.png) · [Renamed archive](gnome/dark/04-renamed-archive.png) · [Report](gnome/dark/replay.json) | [Run](https://github.com/stokaro/arcforge/actions/runs/47945596562) · [Scenario](https://github.com/stokaro/arcforge/blob/83e7637f49c273076818f4c4de9e3d3b82398456/scripts/probe_wayland_archive_rename.py) |
| Plasma 6.6.7, Ubuntu 26.04.1 x64 | 100%, 1600 × 1000 px | [Chooser](plasma/light/01-rename-picker.png) · [Renamed archive](plasma/light/04-renamed-archive.png) · [Report](plasma/light/replay.json) | [Chooser](plasma/dark/01-rename-picker.png) · [Renamed archive](plasma/dark/04-renamed-archive.png) · [Report](plasma/dark/replay.json) | [Run](https://github.com/stokaro/arcforge/actions/runs/47946819558) · [Scenario](https://github.com/stokaro/arcforge/blob/65aa63e0421f32e8f411c68863f50f6a89f40cc3/scripts/probe_wayland_archive_rename.py) |

## Windows

Both Windows replays used the same packaged source in Light at 96 DPI.
ArcForge owned the native Save chooser. The filename editor proposed
`Rename Source` with the extension hidden. The replay confirmed focus return
and source preservation after Escape. It then typed the new filename in the
focused native editor, checked the exact text, confirmed, and verified the
byte-identical ZIP in the original window. The chooser frames are 611 × 473 px.
The workspace including native window decorations is 902 × 661 px.

| Desktop | Chooser and result | Replay report |
| --- | --- | --- |
| Windows Server 2025 x64, build 26100 | [Filename typed](windows/x64/03-new-archive-name.png) · [Renamed archive](windows/x64/04-renamed-archive.png) | [Report](windows/x64/replay.json) |
| Windows 11 ARM64, build 26200 | [Filename typed](windows/arm64/03-new-archive-name.png) · [Renamed archive](windows/arm64/04-renamed-archive.png) | [Report](windows/arm64/replay.json) |

The Windows probe sends real keyboard events after verifying the focused
editor's current text. The Common Item Dialog exposes that editor as a focused
UI Automation pane without a ValuePattern. [Run](https://github.com/stokaro/arcforge/actions/runs/47948255851)
· [Scenario](https://github.com/stokaro/arcforge/blob/ed5a5747de99e78437a9f102496c965438104922/scripts/check_windows_general_settings.ps1)

## Refresh and Rename from the Files row menu

The Windows x64 and ARM64 replays on the same clean package opened a synthetic
ZIP in a nested folder under a seeded portable location. They cached the
folder, collapsed it, added a second ZIP on disk, and reopened the folder.
The cached listing still showed only the original. **Refresh folder** in the
folder row's native menu exposed the second ZIP without changing the open
archive. The active archive's own Files row menu also opened **Rename
archive**. The report checks Escape, confirmation in the same workspace, and
byte preservation for both files.

The composed workspace frames below include the Windows caption at 96 DPI
and are 902 × 661 px. [Run](https://github.com/stokaro/arcforge/actions/runs/47949371669)
· [Scenario](https://github.com/stokaro/arcforge/blob/00e94d90b63f83e206ca02cc3c25830794075ae4/scripts/check_windows_general_settings.ps1)

| Desktop | Cached list, native menu, and refresh result | Replay report |
| --- | --- | --- |
| Windows Server 2025 x64 | [Before](windows/x64/files-row/01-cached-files.png) · [Menu](windows/x64/files-row/02-native-refresh-menu.png) · [After](windows/x64/files-row/03-refreshed-files.png) | [Report](windows/x64/files-row/replay.json) |
| Windows 11 ARM64 | [Before](windows/arm64/files-row/01-cached-files.png) · [Menu](windows/arm64/files-row/02-native-refresh-menu.png) · [After](windows/arm64/files-row/03-refreshed-files.png) | [Report](windows/arm64/files-row/replay.json) |

### GNOME and Plasma Wayland

The same package and fixture sequence passed in both appearances on GNOME
at 200% and Plasma at 100%. The observer confirmed the target pointer
coordinates in the Wayland event log before dispatching real row clicks.
Refresh exposed the new archive, and Rename from the archive row preserved
focus on Escape and the ZIP bytes after confirmation. The frames retain the
3000 × 1940 GNOME and 1600 × 1000 Plasma desktop canvases.
[Run](https://github.com/stokaro/arcforge/actions/runs/47952435031)
· [Scenario](https://github.com/stokaro/arcforge/blob/09923656a2bcce63e4a711f20e0e4e2d6cb3cc58/scripts/probe_wayland_archive_rename.py)

| Desktop | Menu, result, and replay |
| --- | --- |
| GNOME Light | [Menu](gnome/light/files-row/02-files-refresh-menu.png) · [Refreshed workspace](gnome/light/files-row/03-refreshed-files.png) · [Report](gnome/light/files-row/replay.json) |
| GNOME Dark | [Menu](gnome/dark/files-row/02-files-refresh-menu.png) · [Refreshed workspace](gnome/dark/files-row/03-refreshed-files.png) · [Report](gnome/dark/files-row/replay.json) |
| Plasma Light | [Menu](plasma/light/files-row/02-files-refresh-menu.png) · [Refreshed workspace](plasma/light/files-row/03-refreshed-files.png) · [Report](plasma/light/files-row/replay.json) |
| Plasma Dark | [Menu](plasma/dark/files-row/02-files-refresh-menu.png) · [Refreshed workspace](plasma/dark/files-row/03-refreshed-files.png) · [Report](plasma/dark/files-row/replay.json) |

## Windows Recycle Bin and Reveal

On Windows x64 and ARM64, **Move to Recycle Bin** closed the archive and removed
the original path. The probe found the exact original path in the Recycle Bin
and restored only that generated item. The restored ZIP and the sibling were
byte-identical to their pre-operation contents.

**Show in File Explorer** opened the correct folder. The running Explorer
window displayed both synthetic ZIPs, but UI Automation reported both items
unselected. The run failed at that later assertion. The reports below retain
the outcome fields and omit runner window and control dumps.

| Desktop | Recycle Bin and Explorer frames | Replay report |
| --- | --- | --- |
| Windows Server 2025 x64 | [Recycle menu](windows/x64/recycle-and-reveal/08-native-recycle-menu.png) · [Archive closed](windows/x64/recycle-and-reveal/09-recycled-archive-closed.png) · [Explorer](windows/x64/recycle-and-reveal/11-file-explorer-observed.png) | [Report](windows/x64/recycle-and-reveal/replay.json) |
| Windows 11 ARM64 | [Recycle menu](windows/arm64/recycle-and-reveal/08-native-recycle-menu.png) · [Archive closed](windows/arm64/recycle-and-reveal/09-recycled-archive-closed.png) · [Explorer](windows/arm64/recycle-and-reveal/11-file-explorer-observed.png) | [Report](windows/arm64/recycle-and-reveal/replay.json) |

The Windows frames use 96 DPI. The ArcForge workspace is 902 × 661 px and
Explorer is 786 × 593 px. [Run](https://github.com/stokaro/arcforge/actions/runs/47950540139)
· [Scenario](https://github.com/stokaro/arcforge/blob/00d92611d545c3b7b8c92963bda2ba26da6021b0/scripts/check_windows_general_settings.ps1)

### Windows default desktop comparison

On the ordinary Windows x64 hosted desktop, the direct
`SHOpenFolderAndSelectItems` call first opened a new Explorer window and
returned success. Explorer showed the requested folder with neither item
selected. The probe closed that window and invoked ArcForge's **Show in File
Explorer** on the unchanged sibling ZIP. Explorer selected that ZIP, and both
documented forms of the direct API call preserved the selection in the open
window. The source and restored ZIP remained byte-identical.

The comparison shows that the native shell can omit selection on first
open, even when its call succeeds. This test verifies ArcForge's result in the
reopened x64 Explorer session. The isolated ARM64 evidence covers the correct
folder and Recycle Bin. An earlier ARM64 attempt to use the default desktop
could not establish foreground focus at startup.

[First Explorer opening](windows/x64/default-explorer/11-file-explorer-native_full_path_cold.png)
· [ArcForge Reveal in reopened Explorer](windows/x64/default-explorer/11-file-explorer-app.png)
· [Report](windows/x64/default-explorer/replay.json)
· [Run](https://github.com/stokaro/arcforge/actions/runs/47954001510)
· [Default ARM64 attempt](https://github.com/stokaro/arcforge/actions/runs/47953584516/job/147097711240)

### First-open Explorer selection with the fix

Two fresh Windows Server 2025 x64 jobs used the ordinary desktop in Light at
96 DPI. Both built the native-capture debug binary from clean checkout
`2f4a141b10a2a534bb8e32e4a6c88ce9a65689d5`. The Explorer frames retain the
native window chrome at 786 × 593 px. ArcForge was the first action to open
that folder. UI Automation verified the selected item before either direct
shell control ran. The ZIPs matched their original bytes after the replay.

| Fixture | First ArcForge Reveal | Result |
| --- | --- | --- |
| `Refreshed.zip`, never moved | [Explorer](windows/x64/first-explorer/stable/01-explorer-selection.png) | [Build and report](windows/x64/first-explorer/stable/replay.json) |
| `Renamed Archive.zip`, restored from the Recycle Bin | [Explorer](windows/x64/first-explorer/restored/01-explorer-selection.png) | [Build and report](windows/x64/first-explorer/restored/replay.json) |

The [baseline on packaged `2c57d9c6`](https://github.com/stokaro/arcforge/actions/runs/47954835528)
opened the right folder with both rows unselected in both cases. The
[passing build and raw replays](https://github.com/stokaro/arcforge/actions/runs/47956949952)
use the same [native observer](https://github.com/stokaro/arcforge/blob/2f4a141b10a2a534bb8e32e4a6c88ce9a65689d5/scripts/check_windows_general_settings.ps1)
and a fresh two-file ZIP fixture per job. The changed selection path is
specific to Windows. GNOME and Plasma evidence follows below.

On the hosted Windows ARM64 Default desktop, a foreground
`Windows.UI.Core.CoreWindow` covered the workspace before either test could
invoke Reveal. On an isolated ARM64 desktop the same fix opened Explorer at
the correct location for both the untouched and restored ZIPs, with both
rows unselected. Both direct shell controls returned `E_ABORT` there.
A repeat with the unchanged packaged `34d194ba` executable temporarily raised
only ArcForge's own test window for a hit-tested activation click. It restored
the window order before continuing. The same foreground system window still
covered the test caption in both fresh jobs, before either Reveal command.
The later [ordinary ARM64 replay](#default-windows-arm64-first-open-selection)
qualified both cases on the Default desktop.
[Packaged Default retry](https://github.com/stokaro/arcforge/actions/runs/48029247571)
[Default-desktop results](https://github.com/stokaro/arcforge/actions/runs/47958727280)
· [Isolated-desktop results](https://github.com/stokaro/arcforge/actions/runs/47959636457)

### Default Windows ARM64 first-open selection

The clean [Windows ARM64 release package at 42890c6e](https://github.com/stokaro/arcforge/actions/runs/48057816292)
ran on the ordinary Default desktop of Windows 11 build 26200. The ArcForge
workspace was 900 × 660 at 96 DPI in Light. The 902 × 661 ArcForge frame
includes the native menu and window controls. The 786 × 593 Explorer
captures show the selected row and status bar. The Explorer toolbar was
blank in these observer frames. UI Automation verified the exact fixture
folder and selection.

| Synthetic case | First Show in File Explorer invocation | Evidence |
| --- | --- | --- |
| Stable archive | Explorer selected Refreshed and left Rename Source unselected. | [Explorer](windows/arm64/default-first-reveal/stable-selected.png) · [Report excerpt](windows/arm64/default-first-reveal/stable-replay.json) |
| Restored from the Recycle Bin | Explorer selected Renamed Archive and left Refreshed unselected. Restoring the archive independently preserved its exact bytes. | [ArcForge menu](windows/arm64/default-first-reveal/restored-reveal-menu.png) · [Explorer](windows/arm64/default-first-reveal/restored-selected.png) · [Report excerpt](windows/arm64/default-first-reveal/restored-replay.json) |

The two replays start with a synthetic ZIP containing `KeepMarker.txt`. A
second archive appears after refreshing the pinned test folder. Invoke Show
in File Explorer for it while Explorer has yet to open the folder. For the
restored case, rename the original archive, move it to the Recycle Bin,
restore it independently, and invoke the same Files-row action. The script
checks the target and sibling selection before running its direct shell
controls. The test runner finished its Windows setup with its optional
privacy switches off before ArcForge launched.

[Passing stable artifact](https://github.com/stokaro/arcforge/actions/runs/48110261823/artifacts/16188533817) ·
[Passing restored artifact](https://github.com/stokaro/arcforge/actions/runs/48110261823/artifacts/16188519544) ·
[Pinned workflow](https://github.com/stokaro/arcforge/blob/dd5380a83215a32b32c673061b6bd9aa3ee762d7/.github/workflows/windows-general-settings-473.yml) ·
[Packaged executable identity](windows/arm64/default-first-reveal/build-info.json) ·
[Original PNG checksums](windows/arm64/default-first-reveal/SHA256SUMS)

## GNOME and Plasma Trash and Reveal

Both Wayland desktops used the same clean package and nested synthetic Files
fixture at the scales above. **Move to Trash** closed the archive, and the
per-replay Trash contained an entry recording the exact original path. That
archive and its sibling matched their original bytes. **Show in File Manager**
then opened the fixture folder and selected the sibling archive.

Dolphin exposed that selection in AT-SPI. Nautilus displayed the exact
filename and byte count in its selection status on both captures. The
Nautilus observer checked that visible text because its accessible tree did
not expose the selected icon.

| Desktop | Original Trash and Reveal frames | Replay report |
| --- | --- | --- |
| GNOME Light | [Trash menu](gnome/light/trash-and-reveal/08-files-trash-menu.png) · [Archive closed](gnome/light/trash-and-reveal/09-trashed-archive-closed.png) · [Nautilus](gnome/light/trash-and-reveal/11-revealed-archive-selected.png) | [Report](gnome/light/trash-and-reveal/replay.json) |
| GNOME Dark | [Trash menu](gnome/dark/trash-and-reveal/08-files-trash-menu.png) · [Archive closed](gnome/dark/trash-and-reveal/09-trashed-archive-closed.png) · [Nautilus](gnome/dark/trash-and-reveal/11-revealed-archive-selected.png) | [Report](gnome/dark/trash-and-reveal/replay.json) |
| Plasma Light | [Trash menu](plasma/light/trash-and-reveal/08-files-trash-menu.png) · [Archive closed](plasma/light/trash-and-reveal/09-trashed-archive-closed.png) · [Dolphin](plasma/light/trash-and-reveal/11-revealed-archive-selected.png) | [Report](plasma/light/trash-and-reveal/replay.json) |
| Plasma Dark | [Trash menu](plasma/dark/trash-and-reveal/08-files-trash-menu.png) · [Archive closed](plasma/dark/trash-and-reveal/09-trashed-archive-closed.png) · [Dolphin](plasma/dark/trash-and-reveal/11-revealed-archive-selected.png) | [Report](plasma/dark/trash-and-reveal/replay.json) |

[GNOME job](https://github.com/stokaro/arcforge/actions/runs/47953286715/job/147096686474)
· [GNOME scenario](https://github.com/stokaro/arcforge/blob/486b747cf506d496e47a43986478156441a23b64/scripts/probe_wayland_archive_rename.py)
· [Plasma job](https://github.com/stokaro/arcforge/actions/runs/47952458194/job/147093791536)
· [Plasma scenario](https://github.com/stokaro/arcforge/blob/63141dff12cbfa9c33c65de5e7289b74b865e0b8/scripts/probe_wayland_archive_rename.py)

## Move Archive To without destinations

[Empty destination list on X11](move-to/openbox/01-no-places.png) (#800).
The File submenu shows **Move to Trash**, one separator, **Other Folder…**
and **Edit Places…**. The only horizontal line across the submenu interior
is at y = 424 px. Closing the menu with Escape and quitting with Alt+F4
left the ZIP byte-for-byte unchanged.

The [Linux x64 package](https://github.com/stokaro/arcforge/actions/runs/49661228156/artifacts/16939600264)
came from CI at `3fe946241d6c9dd5ef27dcb9d7143db41ebded01`, with the full
edition and a clean source tree. We checked the tarball against its SHA-256
file and read the revision from `BUILD-INFO.json`. This is the original
1440 × 960 Xvfb desktop at 1× on Ubuntu 24.04.5, including Openbox 3.6.1
window decorations. The client measured 1180 × 740 in the light appearance.

To repeat, use a temporary home without Desktop, Documents or Downloads
and a fresh portable profile with an empty `favorite_places` array. Create
`Relocation.zip` with two stored entries, `Notes.txt` and `Docs/Readme.txt`.
Open it and wait until the two rows and the archive summary appear. Press
Alt+F, hover over **Move Archive To** and capture the screen once all three
commands appear. The shared menu tests also cover standard folders and
favorite places. This frame covers Linux only.

## Move Archive To a pinned or chosen folder

Open the synthetic `Relocation.zip`, then use **File → Move Archive To** and
choose **Pinned destination**. ArcForge reopened the archive in the same
window, and the original path was vacant. With the archive marker selected,
opening **Other Folder…** and pressing Escape kept the selection, on-disk
location, bytes, and keyboard focus. Opening the native picker again and
choosing its **Chosen destination** child moved the ZIP there. The final
location held the only copy, its bytes matched the original, and **Open
Recent** reopened the same archive after **Close Archive**. Each replay also
checked that the portable settings kept only the current path.

The [four passing native jobs](https://github.com/stokaro/arcforge/actions/runs/49421206085)
use the exact [packaged main build](https://github.com/stokaro/arcforge/actions/runs/49383728138)
from `194b69f10fe0f8dc6b2cb1d9c12881199aa0eb49`. They verify the bundle checksum
and source revision before running the native menu and picker. The desktop
frames use Light appearance. GNOME Shell 46.0 and Plasma 6.6.7 Wayland use
original 1600 × 1000 desktop captures with window controls at 1×. Windows
Server 2025 x64 and Windows 11 ARM64 use original 902 × 661 composed captures
with the native caption at 96 DPI.

| Desktop | Pinned destination | Chosen destination | Replay |
| --- | --- | --- | --- |
| GNOME Wayland x64 | [Frame](move-to/gnome/01-moved-to-pin.png) | [Frame](move-to/gnome/03-moved-to-chosen-folder.png) | [Result](move-to/gnome/replay.json) |
| Plasma Wayland x64 | [Frame](move-to/plasma/01-moved-to-pin.png) | [Frame](move-to/plasma/03-moved-to-chosen-folder.png) | [Result](move-to/plasma/replay.json) |
| Windows Server 2025 x64 | [Frame](move-to/windows-x64/01-moved-to-pin.png) | [Frame](move-to/windows-x64/03-moved-to-chosen-folder.png) | [Result](move-to/windows-x64/replay.json) |
| Windows 11 ARM64 | [Frame](move-to/windows-arm64/01-moved-to-pin.png) | [Frame](move-to/windows-arm64/03-moved-to-chosen-folder.png) | [Result](move-to/windows-arm64/replay.json) |

Use [the Wayland replay](../../scripts/check_wayland_archive_move.py) with
[`run_linux_desktop_replay.sh`](../../scripts/run_linux_desktop_replay.sh) or
[the Windows replay](../../scripts/check_windows_archive_move.ps1) via
`run_windows_native_desktop.ps1 -Check ArchiveMove` on a disposable runner.
These are same-volume moves. The replays leave cross-volume and overwrite
handling to the separate relocation tests.

The CI artifacts contain the native folder picker frames in addition to the workspace results.
[GNOME](https://github.com/stokaro/arcforge/actions/runs/49421206085/artifacts/16823887229) ·
[Plasma](https://github.com/stokaro/arcforge/actions/runs/49421206085/artifacts/16824746819) ·
[Windows x64](https://github.com/stokaro/arcforge/actions/runs/49421206085/artifacts/16824107209) ·
[Windows ARM64](https://github.com/stokaro/arcforge/actions/runs/49421206085/artifacts/16824956676)
