# Install and remove the macOS command-line tool

[Packaged app and observer](https://github.com/stokaro/arcforge/tree/7b512394048c8298e45376322af9677cbf3f8d6d)
· [Hosted run](https://github.com/stokaro/arcforge/actions/runs/49726983589)
· [Installation behavior](../../docs/install-macos.md)

The direct-download app ran on macOS 15.8.3 (24H241) on Intel and
Apple silicon and on macOS 26.7.3 (25G342) on Apple silicon. The replay
checked both appearances on each system. The Apple silicon displays were
1024 × 768 and the Intel display was 1920 × 1080, all at 1×. These are
the original screen regions containing the active menu and each AppKit
alert. They omit the rest of the desktop.

| Action | macOS 26 light | macOS 26 dark | macOS 15 |
| --- | --- | --- | --- |
| ArcForge menu | [ArcForge menu](macos-26-light/01-command-menu.png) | [ArcForge menu](macos-26-dark/01-command-menu.png) | [Apple silicon](macos-15-arm64/01-command-menu-light.png) · [Intel](macos-15-intel/01-command-menu-dark.png) |
| Location and authorization | [Location and authorization](macos-26-light/02-location.png) | [Location and authorization](macos-26-dark/02-location.png) | [Apple silicon](macos-15-arm64/02-location-dark.png) · [Intel](macos-15-intel/02-location-light.png) |
| Installed, PATH missing | [Installed, PATH missing](macos-26-light/03-installed.png) | [Installed, PATH missing](macos-26-dark/03-installed.png) | [Apple silicon](macos-15-arm64/03-installed-light.png) · [Intel](macos-15-intel/03-installed-dark.png) |
| Repair after moving the app | [Repair after moving the app](macos-26-light/04-repair.png) | [Repair after moving the app](macos-26-dark/04-repair.png) | [Apple silicon](macos-15-arm64/04-repair-dark.png) · [Intel](macos-15-intel/04-repair-light.png) |
| Confirm removal | [Confirm removal](macos-26-light/05-remove.png) | [Confirm removal](macos-26-dark/05-remove.png) | [Apple silicon](macos-15-arm64/05-remove-light.png) · [Intel](macos-15-intel/05-remove-dark.png) |
| Conflict with an existing file | [Conflict with an existing file](macos-26-light/06-conflict.png) | [Conflict with an existing file](macos-26-dark/06-conflict.png) | [Apple silicon](macos-15-arm64/06-conflict-dark.png) · [Intel](macos-15-intel/06-conflict-light.png) |

AppKit stacks the location choices vertically. Repair names the affected
link. Cancel is the default when removing it. The system shows the
command in a single line on 15 and breaks it after the bin directory on
26. In a shell it is one line, `export PATH="$HOME/.local/bin:$PATH"`.

## Reproduce

Use a disposable session with screen recording and input permissions.
Create a ZIP named `Field Notes.zip` with `Notes.txt` containing
`Example`. Set `ARCFORGE_CAPTURE_CLI_LINK` to the ZIP's absolute path and
`ARCFORGE_CAPTURE_APPEARANCE` to `light` or `dark`. Compile
[the Swift driver](../../scripts/capture_macos_settings_activity.swift)
and pass the direct-download app and an empty output directory.
[The workflow](https://github.com/stokaro/arcforge/blob/7b512394048c8298e45376322af9677cbf3f8d6d/.github/workflows/probe-native-cli-link.yml)
checks both executables' architectures before the first launch.

The driver copies the bundle and sets up a temporary home. It chooses
Only for Me, verifies the symlink and compares `arcforge-cli --version`
from a fresh zsh with the bundled executable. It repeats installation,
moves the app, repairs the stale link and checks the new target.
Cancel preserves the link. Remove deletes only the link. An unrelated
file at the same path survives a new installation attempt. The test
checks the All Users choice without requesting administrator access.
The [link tests](../../crates/platform-macos/src/macos/cli_tool/link/tests.rs)
exercise the cancellation handler with a simulated authorization cancel.

The initial macOS 26 Intel run stopped before the menu opened. The
[main thread](https://github.com/stokaro/arcforge/actions/runs/49729370384)
waited on the path bar's system icon. A [comparison with stock AppKit](https://github.com/stokaro/arcforge/actions/runs/49730183849)
also timed out on a system icon request, both with the runner's default
home directory and with the test home.

## macOS 26 on Intel

The [next packaged build](https://github.com/stokaro/arcforge/tree/0535c29bf79f2de23c0f173b1eea166e77a7572a)
uses template symbols for the path bar. The [workspace opened on all four
systems](https://github.com/stokaro/arcforge/actions/runs/49731540656).
On the hosted Intel guest running 26.7.3 (25G342), creating an
[AppKit alert](https://github.com/stokaro/arcforge/actions/runs/49734309265)
then hit the same service. The [stock dialog test](https://github.com/stokaro/arcforge/actions/runs/49735843003)
reproduced the timeout without ArcForge.

The Intel replay first checked a stock alert and a workspace icon. When
the icon service repeatedly crashed, the disposable runner used the
[hosted image workaround](https://github.com/actions/runner-images/issues/14751#issuecomment-7260775432)
for that service and repeated the control. The application itself makes no changes
to system services. These are native captures on the repaired guest, at 1× on a
1920 × 1080 display. The workspace includes the window frame. The menu
and alert images show just the relevant screen regions.

The [Intel observer](https://github.com/stokaro/arcforge/tree/d85e803dc7780c24674a61a7c3814f78315ab247)
used the keyboard for the first command, then invoked enabled menu
items by title through Accessibility after closing the alerts. The
[light and dark reports](https://github.com/stokaro/arcforge/actions/runs/49738441084)
each recorded a successful install, fresh-shell run, repair, removal and
conflict check with zero failures. The job failed **after** both reports
when the disposable guest could not reload its original icon service.
The other [three configurations](https://github.com/stokaro/arcforge/actions/runs/49737456177)
completed both appearances without the workaround.

| View | Light | Dark |
| --- | --- | --- |
| Path bar and workspace | [light](macos-26-intel-light/00-path-bar.png) | [dark](macos-26-intel-dark/00-path-bar.png) |
| Menu | [light](macos-26-intel-light/01-command-menu.png) | [dark](macos-26-intel-dark/01-command-menu.png) |
| Location | [light](macos-26-intel-light/02-location.png) | [dark](macos-26-intel-dark/02-location.png) |
| Installed | [light](macos-26-intel-light/03-installed.png) | [dark](macos-26-intel-dark/03-installed.png) |
| Repair | [light](macos-26-intel-light/04-repair.png) | [dark](macos-26-intel-dark/04-repair.png) |
| Removal | [light](macos-26-intel-light/05-remove.png) | [dark](macos-26-intel-dark/05-remove.png) |
| Conflict | [light](macos-26-intel-light/06-conflict.png) | [dark](macos-26-intel-dark/06-conflict.png) |
