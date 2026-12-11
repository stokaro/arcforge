# Settings, Activity and Find a Command

The windows of #142, #144, #146 and #147 in the real application on each
system, and the Move menu with the folders the user added (#67, #768). One
description of each window is in [`crates/ui-egui/src/forms`](../../crates/ui-egui/src/forms);
AppKit and Win32 show it on macOS and Windows, and ArcForge draws it on
Linux, where no toolkit of the system belongs to the window.

Every entry of the activity logs comes from a real operation in the run.

## Linux

Debian 13 ARM64, Plasma 6.3.6 on Wayland (KWin 6.3.6, Breeze), 1440 × 900 at
1×, built from `1c044ac7`. The frames show the whole desktop, with KWin's
window frames. ArcForge's own appearance was Light and Dark; the desktop stayed
light.

`scripts/run_linux_desktop_replay.sh` with
[`capture_linux_settings_activity.py`](../../scripts/capture_linux_settings_activity.py)
makes them. The replay uses keys only: access keys for the menus, Down from
the search field into the list of pages, the arrow keys for the pages,
Return, and Escape to close.

| Scene | Light | Dark |
| --- | --- | --- |
| Archive after Test Archive | [1](linux/light/01-archive-tested.png) | |
| Menus | [File](linux/light/02-menu-file.png), [Edit](linux/light/02-menu-edit.png), [View](linux/light/02-menu-view.png), [Go](linux/light/02-menu-go.png), [Help](linux/light/02-menu-help.png) | [File](linux/dark/02-menu-file.png) |
| Settings > General | [light](linux/light/03-settings-1-general.png) | [dark](linux/dark/03-settings-1-general.png) |
| Settings > Toolbar | [light](linux/light/03-settings-2-toolbar.png) | [dark](linux/dark/03-settings-2-toolbar.png) |
| Settings > Extracting, Creating and Saving | [light](linux/light/03-settings-3-extracting.png), [light](linux/light/03-settings-4-creating-and-saving.png) | |
| Settings > Opening Files | [light](linux/light/03-settings-5-opening-files.png) | [dark](linux/dark/03-settings-5-opening-files.png) |
| Settings > Formats | [light](linux/light/03-settings-6-formats.png) | [dark](linux/dark/03-settings-6-formats.png) |
| Settings > Places, Passwords, Advanced | [light](linux/light/03-settings-7-places.png), [light](linux/light/03-settings-8-passwords.png), [light](linux/light/03-settings-9-advanced.png) | |
| A search for "quarantine" finds the download mark | [light](linux/light/04-settings-search.png) | |
| Find a Command: "unzip" finds Extract All | [light](linux/light/05-find-a-command.png) | [dark](linux/dark/05-find-a-command.png) |
| Test of a damaged archive, in the KDE alert | [light](linux/light/06-test-failed.png) | [dark](linux/dark/06-test-failed.png) |
| Activity, and the report of the failed test | [list](linux/light/07-activity.png), [report](linux/light/08-activity-report.png) | [report](linux/dark/08-activity-report.png) |
| File > Move Archive To. Backup drive is not connected | [light](linux/light/09-move-archive-to.png) | [dark](linux/dark/09-move-archive-to.png) |
| The archive after the move to Trip archives | [light](linux/light/10-archive-moved.png) | |

`replay.json` beside the frames ([light](linux/light/replay.json),
[dark](linux/dark/replay.json)) has what AT-SPI reports for each window: every
control with its role, name and description, and the focused element. The
windows have their title as accessible name (#766), and no control is without
a name.

The replay also checked that the moved archive has its original bytes and is
no longer in its old folder, that the damaged archive is unchanged, and that
Ctrl+Q ends the process with status 0.

GNOME Shell and Openbox were not captured for this topic. The script accepts
both sessions.

## Windows

Windows Server 2025 Datacenter 24H2 x64, build 26100.33828 (runner image
`win25-vs2026` 20261207.335.1), 1024 × 768 at 96 DPI. A debug build of
`238e8551` with `cargo build --locked --target x86_64-pc-windows-msvc -p
arcforge --features native-capture` and Mesa's software OpenGL. The archive
window has a client area of 960 × 620. The frames are cut from the desktop:
they have the window frames of the system, and where a menu is taller than the
window, a part of the desktop too. ArcForge's own appearance was Light and
Dark.

[`capture_windows_settings_activity.ps1`](../../scripts/capture_windows_settings_activity.ps1)
makes them, with keys only, in the
[run](https://github.com/stokaro/arcforge/actions/runs/48762848521) that also passed
the input replay, the keyboard workflow and the Narrator check. The script
writes the two ZIP files, each with three stored text files. One has a changed
letter in `Photos/Harbor.txt`. It also writes the settings with the four
folders, in a portable home of its own.

| Scene | Light | Dark |
| --- | --- | --- |
| Archive after Test archive | [light](windows/light/01-archive-tested.png) | [dark](windows/dark/01-archive-tested.png) |
| File menu | [light](windows/light/02-menu-file.png) | [dark](windows/dark/02-menu-file.png) |
| Edit menu | [light](windows/light/02-menu-edit.png) | [dark](windows/dark/02-menu-edit.png) |
| View menu | [light](windows/light/02-menu-view.png) | [dark](windows/dark/02-menu-view.png) |
| Go menu | [light](windows/light/02-menu-go.png) | [dark](windows/dark/02-menu-go.png) |
| Help menu | [light](windows/light/02-menu-help.png) | [dark](windows/dark/02-menu-help.png) |
| Settings > General | [light](windows/light/03-settings-1-general.png) | [dark](windows/dark/03-settings-1-general.png) |
| Settings > Toolbar | [light](windows/light/03-settings-2-toolbar.png) | [dark](windows/dark/03-settings-2-toolbar.png) |
| Settings > Extracting | [light](windows/light/03-settings-3-extracting.png) | [dark](windows/dark/03-settings-3-extracting.png) |
| Settings > Creating and saving | [light](windows/light/03-settings-4-creating-and-saving.png) | [dark](windows/dark/03-settings-4-creating-and-saving.png) |
| Settings > Opening files, with the focus in Not archives | [light](windows/light/03-settings-5-opening-files.png) | [dark](windows/dark/03-settings-5-opening-files.png) |
| Settings > Formats, with 7z selected | [light](windows/light/03-settings-6-formats.png) | [dark](windows/dark/03-settings-6-formats.png) |
| Settings > Places, with two folders named Archive. Old server does not exist | [light](windows/light/03-settings-7-places.png) | [dark](windows/dark/03-settings-7-places.png) |
| Settings > Passwords | [light](windows/light/03-settings-8-passwords.png) | [dark](windows/dark/03-settings-8-passwords.png) |
| Settings > Advanced | [light](windows/light/03-settings-9-advanced.png) | [dark](windows/dark/03-settings-9-advanced.png) |
| A search for "quarantine" finds the download mark | [light](windows/light/04-settings-search.png) | [dark](windows/dark/04-settings-search.png) |
| Find a Command: "unzip" selects Extract all, because Extract selected is off | [light](windows/light/05-find-a-command.png) | [dark](windows/dark/05-find-a-command.png) |
| Test of a damaged archive, in the task dialog | [light](windows/light/06-test-failed.png) | [dark](windows/dark/06-test-failed.png) |
| Activity after a failed test, a test and an extraction, as it opens | [light](windows/light/07-activity.png) | [dark](windows/dark/07-activity.png) |
| Report of the failed test | [light](windows/light/08-activity-report.png) | [dark](windows/dark/08-activity-report.png) |
| File > Move archive to, with the focus on R&D archives | [light](windows/light/09-move-archive-to.png) | [dark](windows/dark/09-move-archive-to.png) |
| The archive after the move to R&D archives | [light](windows/light/10-archive-moved.png) | [dark](windows/dark/10-archive-moved.png) |
| A move to a folder that has a file of the same name opens the save panel | [light](windows/light/11-name-taken.png) | [dark](windows/dark/11-name-taken.png) |

`replay.json` beside the frames ([light](windows/light/replay.json),
[dark](windows/dark/replay.json)) has the keys of each step and the control
that has the focus after it, from Microsoft Active Accessibility in the Win32
windows and from UI Automation in the archive window. `03-settings-0-opened`
in it is the same picture as General.

- Settings opens on the list of pages. Tab goes through the page, Close and
  the search field and returns to the list after 8 stops. Enter in the search
  goes to the setting that was found. The first Escape clears the search, the
  second closes Settings.
- Activity opens on its list with the latest operation selected. Find a
  Command opens in its search field, and Enter after "unzip" opens the folder
  panel of Extract all.
- The focus returns to the archive list after Escape in each window.
- The menu shows the name with the ampersand, the two folders named Archive
  with their paths, and Old server is off. Edit places… opens Settings at
  Places. The moved archive has its original bytes.
- In the first Archive folder the name is taken, so the save panel opens. It
  shows the name without `.zip`, as Explorer does. "Field report 2" typed there
  moves the archive to `Field report 2.zip`, and the file that was there does
  not change. Move to Recycle Bin puts the archive in the Recycle Bin, which
  names the folder it came from, and the window is empty then.
- In the same run the tests of `arcforge-platform-windows` passed 11 times in a
  row on the x64 runner and on Windows 11 ARM64.

The UI Automation audit of Settings in an
[earlier run](https://github.com/stokaro/arcforge/actions/runs/48752469533) of
`c9727ea7` has no finding that belongs to ArcForge.

The task dialog stays light, because Windows has no dark one. The save panel
has the appearance of the system, which was light. Other display scales and
Windows 11 were not captured for this topic.
