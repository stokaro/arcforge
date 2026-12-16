# Settings, Activity and Find a Command

The windows of #142, #144, #146 and #147 in the real application on each
system, and the Move menu with the folders the user added (#67, #768). One
description of each window is in [`crates/ui-egui/src/forms`](../../crates/ui-egui/src/forms);
AppKit and Win32 show it on macOS and Windows, and ArcForge draws it on
Linux, where no toolkit of the system belongs to the window.

Every entry of the activity logs comes from a real operation in the run.

## Stop a running test

Use Test Archive on `Survey logs.zip`, open Activity and select the running
row. The result column and the detail area both show progress. After Stop,
the same test reads **Canceled** and Stop is disabled. On macOS the short
result column can end in an ellipsis. The detail area shows the full result.

| System | Running with Stop enabled | After Stop |
| --- | --- | --- |
| macOS 26 | [light](macos/26/light/41-activity-running.png), [dark](macos/26/dark/41-activity-running.png) | [light](macos/26/light/42-activity-stopped.png), [dark](macos/26/dark/42-activity-stopped.png) |
| Windows | [light](windows/light/41-activity-running.png), [dark](windows/dark/41-activity-running.png) | [light](windows/light/42-activity-stopped.png), [dark](windows/dark/42-activity-stopped.png) |
| Linux | [light](linux/light/41-activity-running.png), [dark](linux/dark/41-activity-running.png) | [light](linux/light/42-activity-stopped.png), [dark](linux/dark/42-activity-stopped.png) |

All six light and dark replays used the application and drivers from
`35bd49ed5` (#833). The two probe commits add only the hosted workflow.
Each pair of PNGs comes straight from its run, including the window frame.

- [macOS and Windows, run 49718997397](https://github.com/stokaro/arcforge/actions/runs/49718997397)
  used [`4e51f27e7`](https://github.com/stokaro/arcforge/commit/4e51f27e7412bcb2151af0f84728bc34ab750df3).
  On macOS 26.7.3 (25G342, ARM64), the release app ran on a 1024 × 768
  display at 1×. The [AppKit driver](../../scripts/capture_macos_settings_activity.swift)
  used Command-T, Option-Command-0, Down and AXPress on Stop. The window
  is 720 × 512 pixels. On Windows Server 2025 Datacenter 24H2 (26100.33828,
  x64), the [Windows driver](../../scripts/capture_windows_settings_activity.ps1)
  ran a debug build with native capture on a 1024 × 768 desktop at 96 dpi.
  The window is 825 × 557 pixels.
- [Linux, run 49720481478](https://github.com/stokaro/arcforge/actions/runs/49720481478)
  used [`fa87c6939`](https://github.com/stokaro/arcforge/commit/fa87c693950a58482db2bdc4e1995f699346aeb1).
  The [Linux driver](../../scripts/capture_linux_settings_activity.py)
  ran a debug build on Ubuntu 24.04.5 LTS x86-64, Openbox 3.6.1 and Xvfb
  at 96 dpi. The 1600 × 1000 desktop shows both windows. The Windows and
  Linux drivers used Ctrl+T, Ctrl+J, Home in the list and Space on Stop.

To repeat, follow the [macOS and Windows workflow](https://github.com/stokaro/arcforge/blob/4e51f27e7412bcb2151af0f84728bc34ab750df3/.github/workflows/probe-activity-stop-833.yml)
or the [Linux workflow](https://github.com/stokaro/arcforge/blob/fa87c693950a58482db2bdc4e1995f699346aeb1/.github/workflows/probe-activity-stop-833.yml),
which includes `x11-utils`. Run
`python3 -I scripts/check_running_activity.py make "Survey logs.zip"` in
a fresh directory with the path to the script adjusted as needed. Set
`ARCFORGE_CAPTURE_RUNNING_ACTIVITY` to the absolute path of that archive.
Use a fresh output directory for each appearance.

The [fixture and verifier](../../scripts/check_running_activity.py) produce
128 BZIP2 members of 16 MiB each and a small text file. Test reads the
streams without extracting them. Each driver checks the selected row and
Stop state around both captures, a normal exit and an unchanged ZIP. The
verifier requires exactly one log record containing the schema version,
operation, outcome, expected source, ordered timestamps and exact summary.
It rejects extra fields and the synthetic marker in the file and comment.

## macOS

macOS 26.7.3 (25G342) and 15.8.3 (24H241) on ARM64 GitHub-hosted runners, with
the release package of `47c2dae0` (`cargo xtask package --target
aarch64-apple-darwin`, Xcode 26.3). The source commit in each `BUILD-INFO.json`
is `47c2dae0` with the workflow of the captures. The display is a virtual one of
1480 × 960 points at 2×. Settings is 800 × 540 points, Activity 720 × 512 (720 ×
508 on macOS 15) and the archive window 1180 × 760. Window pictures have the
title bar of the system and no shadow. The menus, the questions of macOS and the
pictures of Activity over the archive are parts of the desktop. The appearance
of the system was light or dark, and ArcForge followed it.

[`capture_macos_settings_activity.swift`](../../scripts/capture_macos_settings_activity.swift)
makes them and runs only on a GitHub-hosted Mac. It uses the keyboard, and the
accessibility action or a click where a step of `report.json` says so. The
pictures of both systems are from [one
run](https://github.com/stokaro/arcforge/actions/runs/48775954732).

| Scene | macOS 26 | macOS 15 |
| --- | --- | --- |
| Settings > General | [light](macos/26/light/01-settings-general.png), [dark](macos/26/dark/01-settings-general.png) | [light](macos/15/light/01-settings-general.png), [dark](macos/15/dark/01-settings-general.png) |
| Settings > Formats, with 7z selected | [light](macos/26/light/02-settings-formats.png), [dark](macos/26/dark/02-settings-formats.png) | [light](macos/15/light/02-settings-formats.png), [dark](macos/15/dark/02-settings-formats.png) |
| Settings > Opening Files, with Not archives | [light](macos/26/light/03-settings-opening.png), [dark](macos/26/dark/03-settings-opening.png) | [light](macos/15/light/03-settings-opening.png), [dark](macos/15/dark/03-settings-opening.png) |
| Settings > Places | [light](macos/26/light/04-settings-places.png), [dark](macos/26/dark/04-settings-places.png) | [light](macos/15/light/04-settings-places.png), [dark](macos/15/dark/04-settings-places.png) |
| Settings > Advanced, with the activity log | [light](macos/26/light/05-settings-advanced.png), [dark](macos/26/dark/05-settings-advanced.png) | [light](macos/15/light/05-settings-advanced.png), [dark](macos/15/dark/05-settings-advanced.png) |
| A search for "archive" in Settings | [light](macos/26/light/06-settings-search.png), [dark](macos/26/dark/06-settings-search.png) | [light](macos/15/light/06-settings-search.png), [dark](macos/15/dark/06-settings-search.png) |
| Activity: report of a canceled test | [light](macos/26/light/07-activity-canceled.png), [dark](macos/26/dark/07-activity-canceled.png) | [light](macos/15/light/07-activity-canceled.png), [dark](macos/15/dark/07-activity-canceled.png) |
| Activity: report of a test that found damage | [light](macos/26/light/08-activity-failed-test.png), [dark](macos/26/dark/08-activity-failed-test.png) | [light](macos/15/light/08-activity-failed-test.png), [dark](macos/15/dark/08-activity-failed-test.png) |
| Activity: report of an extraction | [light](macos/26/light/09-activity-extraction.png), [dark](macos/26/dark/09-activity-extraction.png) | [light](macos/15/light/09-activity-extraction.png), [dark](macos/15/dark/09-activity-extraction.png) |
| Activity over the archive window | [light](macos/26/light/10-activity-over-the-archive.png), [dark](macos/26/dark/10-activity-over-the-archive.png) | [light](macos/15/light/10-activity-over-the-archive.png), [dark](macos/15/dark/10-activity-over-the-archive.png) |
| File menu | [light](macos/26/light/11-menu-file.png), [dark](macos/26/dark/11-menu-file.png) | [light](macos/15/light/11-menu-file.png), [dark](macos/15/dark/11-menu-file.png) |
| Edit menu | [light](macos/26/light/12-menu-edit.png), [dark](macos/26/dark/12-menu-edit.png) | [light](macos/15/light/12-menu-edit.png), [dark](macos/15/dark/12-menu-edit.png) |
| View menu | [light](macos/26/light/13-menu-view.png), [dark](macos/26/dark/13-menu-view.png) | [light](macos/15/light/13-menu-view.png), [dark](macos/15/dark/13-menu-view.png) |
| Go menu | [light](macos/26/light/14-menu-go.png), [dark](macos/26/dark/14-menu-go.png) | [light](macos/15/light/14-menu-go.png), [dark](macos/15/dark/14-menu-go.png) |
| Window menu | [light](macos/26/light/15-menu-window.png), [dark](macos/26/dark/15-menu-window.png) | [light](macos/15/light/15-menu-window.png), [dark](macos/15/dark/15-menu-window.png) |
| Help menu: "extract" in AppKit's search field | [light](macos/26/light/16-menu-help.png), [dark](macos/26/dark/16-menu-help.png) | [light](macos/15/light/16-menu-help.png), [dark](macos/15/dark/16-menu-help.png) |
| Tab on every control, with Keyboard navigation on | [light](macos/26/light/17-keyboard-navigation.png) | [light](macos/15/light/17-keyboard-navigation.png) |
| ZIP: macOS asks, the answer is Keep | [question](macos/26/light/18-default-zip-kept-question.png), [after it](macos/26/light/18-default-zip-kept.png) | no question |
| TAR: Keep for .tgz only | [question](macos/26/light/19-default-tar-partly-changed-question.png), [after it](macos/26/light/19-default-tar-partly-changed.png) | no question |
| ZIP opens with ArcForge | [question](macos/26/light/20-default-zip-changed-question.png), [after it](macos/26/light/20-default-zip-changed.png) | [light](macos/15/light/20-default-zip-changed.png) |
| TAR opens with ArcForge | [question](macos/26/light/21-default-tar-changed-question.png), [after it](macos/26/light/21-default-tar-changed.png) | [light](macos/15/light/21-default-tar-changed.png) |
| Places with four added folders, the focus back on Add… | [light](macos/26/light/22-places-added.png) | [light](macos/15/light/22-places-added.png) |
| Move menu. Old Backups is no longer on the disk | [light](macos/26/light/23-move-menu.png) | [light](macos/15/light/23-move-menu.png) |
| Move in the overflow menu of a 900-point window | [light](macos/26/light/24-move-menu-in-overflow.png) | [light](macos/15/light/24-move-menu-in-overflow.png) |

`report.json` of [macOS 26](macos/26/report.json) and [macOS
15](macos/15/report.json) has the keys of each step, the element with the focus
after it (`AXFocusedUIElement`), the controls of each window and the items of
each menu.

- Command-Comma opens Settings with the focus in the list of pages, and
  Option-Command-0 opens Activity with the focus in its list. Command-W closes
  only that window. The focus returns to the same archive row, and the arrow
  keys move it.
- With Keyboard navigation on, Tab reaches every control of each page and
  returns to the list of pages. It does not stop at a scroll bar.
- No control of the two windows is without an accessible name.
- The panel of Add… is a sheet of Settings, and the focus returns to Add….
- The default application was read back with `NSWorkspace`. macOS 15 changes it
  at once. macOS 26 asks first, once for ZIP and four times for the types of TAR,
  and changes a type only after Use "ArcForge". After Keep, the page says which
  extensions another application still opens.
- Client Work in the Move menu moved the archive, and the window kept it open.
  Edit Places… opens Settings at Places from the toolbar and from its overflow
  menu.

An archive opened at the start of ArcForge has no focused element before the
first key (#728).

In a window 900 points wide, the icons of macOS 15 leave room for the Archive
group, and those of macOS 26 do not. The script therefore chooses Toolbar Icons
and Text on macOS 15 before it opens the overflow menu.
`scripts/check_macos_toolbar_overflow.swift` compares that menu with the hidden
buttons at two widths, in CI on macOS 15 (#777).

VoiceOver, Increase Contrast, Intel and macOS 11 to 14 were not checked for this
topic.

## Linux

Debian 13 ARM64, Plasma 6.3.6 on Wayland (KWin 6.3.6, Breeze), 1440 × 900 at
1×, built from `309ac681`. The frames show the whole desktop, with KWin's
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

### ZIP default application (#819)

The [packaged ARM64 build](https://github.com/stokaro/arcforge/actions/runs/49061526775/artifacts/16654494690)
at `3d932f7c` ran on Debian 13.8 with Plasma 6.3.6 on Wayland, Breeze Light,
and a 1440 × 900 desktop at 1×. The
[replay](../../scripts/capture_linux_default_app.py) uses a fresh XDG profile
and a synthetic ZIP. It selects ZIP in Formats and presses Return on
[Always Open with ArcForge](linux/default-app-zip/01-zip-default-button.png).
Afterward, [the Formats row shows ArcForge](linux/default-app-zip/02-zip-default-arcforge.png).
Both `gio mime application/zip` and `xdg-mime query default application/zip`
observe the change from the fixture's other desktop entry to ArcForge's.
[Command output](linux/default-app-zip/default-application.txt).

Run `scripts/run_linux_desktop_replay.sh plasma APPLICATION OUTPUT SOURCE capture_linux_default_app.py`
with the unpacked executable and desktop entry from the same package.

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

### ZIP default application (#819)

The [hosted replay](https://github.com/stokaro/arcforge/actions/runs/49074800521)
installed the full x64 MSI built at `3d932f7c` on Windows Server 2025
Datacenter 24H2 (26100.33828), at 1024 × 768 with Light appearance. It
compared the installed executable with the portable package from the same
build and confirmed the per-user registration for ZIP.

Enter on [Open default apps settings…](windows/default-app-zip/01-zip-default-button.png)
opened [Apps > Default apps > ArcForge](windows/default-app-zip/02-windows-default-apps.png).
UI Automation confirmed the foreground Settings page and its extension
rows. The ArcForge frame shows its Settings window. The Windows frame shows
the Default apps content pane, with the account sidebar outside the crop.
The UI Automation report is in the [replay artifact](https://github.com/stokaro/arcforge/actions/runs/49074800521/artifacts/16660065223).

Use `capture_windows_settings_activity.ps1 -Application APPLICATION -Output OUTPUT -DefaultApps`
with the application installed by its MSI in an interactive hosted session.
