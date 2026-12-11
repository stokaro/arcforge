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
