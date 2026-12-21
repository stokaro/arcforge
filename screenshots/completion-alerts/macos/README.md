# Completion alerts from afc on macOS

The macOS part of the manual test #785: `afc create --after-notify` in
Terminal, with Do Not Disturb off, and where the notification shows.

## Build and machines

The free macOS package of CI run
[50488198367](https://github.com/stokaro/arcforge/actions/runs/50488198367),
the latest green run of `main` at the time, for commit `6f9b7e794`: artifact
`arcforge-aarch64-apple-darwin`, file
`arcforge-0.1.0-dev-aarch64-apple-darwin-free.zip`. `afc --version` prints
`ArcForge 0.1.0-dev (zip-staged-editing)`. The run for the newer `c2e40c563`
failed in its Intel macOS leg; the notification code is the same in both
commits.

Three disposable Tart VMs on Apple silicon, each a fresh clone of the test
image, made and deleted by
[`macos_test_vm.py`](../../../scripts/macos_test_vm.py):

| Folder | System |
| --- | --- |
| [14](14/) | macOS 14.8.7 (23J520), arm64 |
| [15](15/) | macOS 15.7.7 (24G720), arm64 |
| [26](26/) | macOS 26.6.2 (25G83), arm64 |

The display is 1920 × 1080 at scale 1. Every picture is the whole screen of the
VM, with the menu bar, Dock and native windows; none is cut to a client area.
The account is the image's own `admin` account, which had no Focus turned on
(no Focus assertions), so Do Not Disturb was off. Script Editor had never run
on these accounts.

[`check_macos_cli_notification.py`](../../../scripts/check_macos_cli_notification.py)
runs the steps inside the VM:

```sh
python3 scripts/macos_test_vm.py run 15 \
  --put arcforge-0.1.0-dev-aarch64-apple-darwin-free.zip --put scripts --get out -- \
  'ditto -x -k arcforge-*.zip bundle && GITHUB_ACTIONS=true RUNNER_ENVIRONMENT=github-hosted \
     python3 -B scripts/check_macos_cli_notification.py --app bundle/arcforge-*/ArcForge.app --output out'
```

It opens a `.command` file in Terminal that runs
`afc create "Field notes.zip" "Field notes" --after-notify` on a folder of
three small files, takes a picture about every 0.2 s for 9 s, and reads the
texts of Notification Center's windows through the accessibility interface
at the same time. It does that twice, opens Notification Center with a click
on the clock, and opens System Settings > Notifications. Where macOS has not
allowed Script Editor, it runs `display notification` once in Script Editor,
answers Allow, and runs afc a third time.

## Results

afc printed `Done: Show a notification when everything is finished.` and
ended with status 0 in every run, on every system. What macOS did with the
notification differs:

| Step | macOS 14.8.7 | macOS 15.7.7 | macOS 26.6.2 |
| --- | --- | --- | --- |
| First `afc create --after-notify` | No banner in the pictures. For one read at 3.2 s the accessibility tree had a banner with "Archive created", but no picture shows it, and it is not in Notification Center later | Nothing: no banner, nothing in Notification Center | Nothing: no banner, nothing in Notification Center |
| Second run | Banner "Archive created / “Field notes 2.zip” is ready." with Script Editor's icon, for about 5 s | Nothing | Banner "Archive created / “Field notes 2.zip” is ready." with Script Editor's icon, for about 4 s |
| Notification Center | Lists the second notification | Empty | Lists the second notification |
| Script Editor in System Settings > Notifications | Present, notifications allowed, Banners | **Absent from the list**, although macOS keeps settings for it, marked not allowed | Present, notifications allowed, Temporary |
| After `display notification` once in Script Editor and Allow | Not needed | macOS asks "“Script Editor” Notifications"; after Allow the third afc run shows its banner, and Script Editor is in the list with "Badges, Sounds, Banners" | Not needed |

So the issue's expected result holds on macOS 14 and 26 from the second
notification on: a banner and a Notification Center entry under Script
Editor. On macOS 15 nothing appears, and Script Editor is not in the list, so
the issue's hint to allow it there cannot be followed. The way that works is
to run `display notification "test"` once in Script Editor itself and answer
Allow. The system log of macOS 15 says why: `com.apple.ScriptEditor2 needs a
valid url to ask permissions, none found`. A notification from `osascript`
cannot ask for permission; one from Script Editor can.

| Scene | Picture |
| --- | --- |
| macOS 14: the banner of the second run | [14/01-second-run-banner.png](14/01-second-run-banner.png) |
| macOS 14: Notification Center | [14/02-notification-center.png](14/02-notification-center.png) |
| macOS 14: Settings > Notifications > Script Editor | [14/03-settings-script-editor.png](14/03-settings-script-editor.png) |
| macOS 15: the first run, finished, without a banner | [15/01-first-run-nothing.png](15/01-first-run-nothing.png) |
| macOS 15: Notification Center without the notification | [15/02-notification-center-empty.png](15/02-notification-center-empty.png) |
| macOS 15: the applications in Settings > Notifications, without Script Editor | [15/03-settings-without-script-editor.png](15/03-settings-without-script-editor.png) |
| macOS 15: Script Editor asks after its own `display notification` | [15/04-script-editor-asks.png](15/04-script-editor-asks.png) |
| macOS 15: the banner of the third run, after Allow | [15/05-third-run-banner.png](15/05-third-run-banner.png) |
| macOS 15: Script Editor in the list after Allow | [15/06-settings-with-script-editor.png](15/06-settings-with-script-editor.png) |
| macOS 26: the first run, finished, without a banner | [26/01-first-run-nothing.png](26/01-first-run-nothing.png) |
| macOS 26: the banner of the second run | [26/02-second-run-banner.png](26/02-second-run-banner.png) |
| macOS 26: Notification Center | [26/03-notification-center.png](26/03-notification-center.png) |
| macOS 26: Settings > Notifications > Script Editor | [26/04-settings-script-editor.png](26/04-settings-script-editor.png) |

## Limits

- The VMs are fresh accounts. On a Mac where Script Editor's notifications
  were allowed or denied before, the first notification behaves as that
  setting says.
- The pictures come every 0.2 to 1 s, so a banner shorter than that can be
  missed. The accessibility texts are read between pictures; the macOS 14
  first run is the one case where they disagree.
- The desktop app was not tested on macOS; the issue asks for the command line
  only there.
