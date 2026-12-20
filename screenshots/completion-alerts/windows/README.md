# Completion alerts on Windows

The Windows part of the manual test #785: a preset that shows a notification
after a new archive, the notification while ArcForge is minimized, a click on
it, the icon in the notification area with ArcForge in front, quitting from the
taskbar, and Do Not Disturb.

## Machines

No Windows desktop machine was at hand, so the steps ran on GitHub-hosted
runners, driven by keys, pointer input and UI Automation:

| Folder | Runner | System |
| --- | --- | --- |
| [11-arm64](11-arm64/) | `windows-11-arm`, image `win11-vs2026-arm64` 20261213.244.1 | Windows 11 Enterprise 25H2, build 26200.10251, Arm64. The registry's product name says "Windows 10 Enterprise", as on every Windows 11 |
| [server-2025-x64](server-2025-x64/) | `windows-2025`, image `win25-vs2026` 20261213.340.1 | Windows Server 2025 Datacenter 24H2, build 26100.34034, x64. A Server edition, not Windows 11 |

The screen is 1024 × 768 at 96 DPI. Every picture is the whole screen with the
taskbar and native windows; none is cut to a client area. ArcForge draws with
Mesa 26.3.1's software OpenGL (`opengl32.dll` beside `arcforge.exe`), since the
runners have no GPU driver. Each step makes its archive from its own folder of
100 MiB of random bytes, so each archive takes a few seconds.

## Packaged replay with the fixes

[Run 50616880005](https://github.com/stokaro/arcforge/actions/runs/50616880005)
built the 0.2.0-dev portable ZIP and per-user MSI from
[`76069f862`](https://github.com/stokaro/arcforge/blob/76069f8620c0f41afc6991f0fa0ba661e033cc2b/.github/workflows/probe-884-msi.yml).
The workflow ran `cargo xtask package --target <target> --variant full`
without link-time optimization on the two images above. The sample, desktop
size, scale and input method stayed the same. The screenshots below include
the taskbar and native chrome in the default light theme.

Both machines started with Do Not Disturb on. After turning it off, both
packages passed steps 2 through 6 on each machine. The notification identified
**ArcForge**. Clicking it restored the archive window and removed the icon.
The icon also went away when the app stayed in front or quit from the taskbar.
The Windows Settings sender list included **ArcForge** on both machines.

| System and package | Banner after minimizing | Icon lifetime in front | Notification Center with Do Not Disturb on |
| --- | ---: | ---: | --- |
| [Windows 11 Arm64 · ZIP](11-arm64/current-zip-banner.png) | 2.57 s | 9.7 s | [No entry](11-arm64/current-zip-center.png) |
| [Windows 11 Arm64 · MSI](11-arm64/current-msi-banner.png) | 2.55 s | 9.9 s | [No entry](11-arm64/current-msi-center.png) |
| [Server 2025 x64 · ZIP](server-2025-x64/current-zip-banner.png) | 4.03 s | 10.0 s | [No entry](server-2025-x64/current-zip-center.png) |
| [Server 2025 x64 · MSI](server-2025-x64/current-msi-banner.png) | 2.96 s | 10.0 s | [Entry present](server-2025-x64/current-msi-center.png) |

Do Not Disturb suppressed all four banners. The table records the contents
of Notification Center at the time of each observation. Neither package
can guarantee that Windows keeps an entry. For the individual results see
`alerts/report.json` in the `version-resource-<target>` artifacts of the
[Arm64 job](https://github.com/stokaro/arcforge/actions/runs/50616880005/job/156185545285)
and the [x64 job](https://github.com/stokaro/arcforge/actions/runs/50616880005/job/156185545106).
These observations cover the notification steps only. The installer upgrade
check runs separately.

## Earlier builds

1. The packages of CI run
   [50488198367](https://github.com/stokaro/arcforge/actions/runs/50488198367),
   the latest green run of `main` at the time, for commit `6f9b7e794`:
   artifacts `arcforge-x86_64-pc-windows-msvc` and
   `arcforge-aarch64-pc-windows-msvc`, each with its portable ZIP and MSI. The
   MSI was installed per user with `msiexec /i /qn` and ArcForge started from
   its Start menu shortcut; the portable copy ran from its folder. The run for
   the newer `c2e40c563` failed in its Intel macOS leg; the notification code is
   the same in both commits. Run:
   [50564803455](https://github.com/stokaro/arcforge/actions/runs/50564803455).
2. A release build of `731210355` with the two fixes below, built on the runner
   with `cargo build --locked -p arcforge --bin arcforge --release` (link-time
   optimization off to save time) and started from its folder. This early run
   did not build an MSI. Run:
   [50570778060](https://github.com/stokaro/arcforge/actions/runs/50570778060).

The earlier workflow is `.github/workflows/probe-completion-alerts.yml` on the branch
`probe/completion-alerts`; the steps are
[`check_windows_completion_alerts.ps1`](../../../scripts/check_windows_completion_alerts.ps1).

## Do Not Disturb and notifications

Both runners start with Do Not Disturb on: the quiet-hours profile is 1, and
`SHQueryUserNotificationState` says quiet time, as in the first hour after the
first sign-in. Notifications themselves are on. The check opens Settings >
System > Notifications (`ms-settings:notifications`) and turns the Do not
disturb switch off through UI Automation; the profile then reads 0
([x64](server-2025-x64/01-do-not-disturb-off.png),
[Arm64](11-arm64/01-do-not-disturb-off.png)). Step 6 turns it on the same way
and off again at the end. On the Arm64 image the check first closes the
"Choose privacy settings" screen of the first sign-in with Enter.

## Earlier results

| Step | 6f9b7e794, portable and MSI, both runners | 731210355, both runners |
| --- | --- | --- |
| 1. Do Not Disturb off | Done, see above | Done |
| 2. Preset with "Show a notification"; create from a 100 MiB folder and minimize | **Failed.** The archive was written, but no icon and no notification came while ArcForge was minimized | Passed. The notification came 2.2 to 3.1 s after ArcForge was minimized: ArcForge's icon, "Archive created", "“Survey photos.zip” is ready." |
| 3. Click the notification | Blocked: nothing to click | Passed. The archive window is restored and in front, the icon is gone from the notification area |
| 4. Another archive with ArcForge in front | Passed. The icon went 9.8 s after the notification showed | Passed. The icon went 9.8 to 9.9 s after the notification showed |
| 5. Another archive, minimize, quit from the taskbar | **Failed.** No icon came while minimized | Passed. The notification names “Survey drafts.zip”; ArcForge's icon is in the overflow of the notification area; Close window in the taskbar button's jump list quits ArcForge, and no icon stays |
| 6. Do Not Disturb on, repeat step 2 | Failed as step 2, so it shows nothing about Do Not Disturb | Passed. The icon came after about 2.3 s, but no banner, and the notification center does not list it: "No new notifications" on x64, an older AutoPlay notification only on Arm64 |

On the Arm64 runner the package run also failed step 2 of the portable copy and
step 4 of the MSI for a reason outside ArcForge: a prompt to update WSL opened
in Windows Terminal and took the front. In step 4 the icon then stayed, which is
right, since ArcForge was not in front. The check now stops `wsl.exe` when it
takes the front and opens the menu again.

## Bugs found and fixed

- While the window was minimized, the actions after the archive did not start,
  the notification among them. eframe runs only `App::logic` for a minimized
  window, and the actions started in the interface pass. They now start in
  `ArchiveWorkspace::poll_background` (`dc0b75739`, regression test
  `the_actions_start_while_the_window_is_minimized`). The code is shared, so
  the other desktops had the same fault; only Windows was tested here.
- A click on the notification made winit's event window the foreground and
  left the archive window minimized
  ([before](server-2025-x64/before-fix-step3-after-the-click.png)). That window
  is visible, has no owner and sits above a minimized window, so the search for
  "the first visible window without an owner" found it. Only a window with a
  taskbar button is taken now (`8bda41cc3`, test
  `a_click_finds_the_archive_window_and_not_the_event_window`, which passed on
  both runners).

## Earlier pictures

| Scene | x64 | Arm64 |
| --- | --- | --- |
| Do Not Disturb off in Settings | [01](server-2025-x64/01-do-not-disturb-off.png) | [01](11-arm64/01-do-not-disturb-off.png) |
| The preset's Afterward page with "Show a notification" | [02](server-2025-x64/02-preset-afterward.png) | [02](11-arm64/02-preset-afterward.png) |
| Step 2: the notification while ArcForge is minimized | [03](server-2025-x64/03-step2-notification-while-minimized.png) | [03](11-arm64/03-step2-notification-while-minimized.png) |
| Step 3: after the click | [04](server-2025-x64/04-step3-after-the-click.png) | [04](11-arm64/04-step3-after-the-click.png) |
| Step 4: the notification with ArcForge in front | [05](server-2025-x64/05-step4-notification-in-front.png) | [05](11-arm64/05-step4-notification-in-front.png) |
| Step 4: the icon gone | [06](server-2025-x64/06-step4-icon-gone.png) | [06](11-arm64/06-step4-icon-gone.png) |
| Step 5: the notification area before quitting | [07](server-2025-x64/07-step5-notification-area-before-quitting.png) | [07](11-arm64/07-step5-notification-area-before-quitting.png) |
| Step 5: the jump list of the taskbar button | [08](server-2025-x64/08-step5-jump-list.png) | [08](11-arm64/08-step5-jump-list.png) |
| Step 5: the notification area after quitting | [09](server-2025-x64/09-step5-notification-area-after-quitting.png) | [09](11-arm64/09-step5-notification-area-after-quitting.png) |
| Step 6: Do Not Disturb on | [10](server-2025-x64/10-step6-do-not-disturb-on.png) | [10](11-arm64/10-step6-do-not-disturb-on.png) |
| Step 6: no banner while the icon is there | [11](server-2025-x64/11-step6-no-banner.png) | [11](11-arm64/11-step6-no-banner.png) |
| Step 6: the notification center | [12](server-2025-x64/12-step6-notification-center.png) | [12](11-arm64/12-step6-notification-center.png) |
| Package: the portable copy's notification in step 4 | [package-01](server-2025-x64/package-01-portable-step4-notification.png) | [package-01](11-arm64/package-01-portable-step4-notification.png) |
| Package: minimized in step 5, nothing came | [package-02](server-2025-x64/package-02-portable-step5-minimized-nothing.png) | [package-02](11-arm64/package-02-portable-step5-minimized-nothing.png) |
| Package: the installed copy's notification in step 4 | [package-03](server-2025-x64/package-03-msi-step4-notification.png) | [package-03](11-arm64/package-03-msi-step4-notification.png) |

Some Arm64 pictures show a WSL prompt in Windows Terminal, which the runner
opened during the run.

## How the check sees the notification

The notification is not in the windows that `EnumWindows` or UI Automation list.
`WindowFromPoint` above the taskbar's right end finds it: a
`Windows.UI.Core.CoreWindow` named "New notification" of ShellExperienceHost.
Its text is read with the Windows OCR engine (`Windows.Media.Ocr`, en-US), which
reads a typographic quote as `YQ` at times. The icon is ArcForge's message-only
window of class `ArcForgeNotification` and `Shell_NotifyIconGetRect`. The
names in the notification area come from the taskbar's UI Automation tree and
the overflow window.

## Limits

- The runners are not Windows 11 Home or Pro on hardware, and nobody moved a
  mouse. The pointer input is injected.
- In the earlier builds Windows named the sender `arcforge.exe` in the
  notification and in Settings. These captures predate the product name in
  the executable's version resource. See [current behavior](../../../docs/post-actions.md#notifications).
- After a click on one notification, the runners kept the next ones on the
  screen until the pointer had passed over them and left; even an icon removed
  with `NIM_DELETE` left its notification there. A small program that makes the
  same `Shell_NotifyIconW` calls as ArcForge does the same (the
  `probe_windows_balloon_lifetime.ps1` script on the probe branch), so this is
  the shell of these images. The check moves the pointer over such a
  notification and away before the next step. Whether a desktop with a real
  mouse does this is not verified.
