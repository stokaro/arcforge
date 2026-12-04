# Accessibility in the ArcForge Settings window

The [before replay](https://github.com/stokaro/arcforge/actions/runs/47220042967)
used product source `5a3b6b365af8184ee7182e9a671bf16663bcc7b6`.
On Windows 11 ARM64 and Windows Server 2025 x64, the root workspace's
Open and Files buttons were visible to UI Automation. The separate Settings
window returned zero descendants even with a visible General page.

The replays here build product source
`910aefb1ed012abe73cef092c74ef6ff4e522915` with
`cargo build --locked --target <target> -p arcforge`. The workspace starts
empty and uses a fresh portable home in light appearance. See the
[eframe source inventory](../../docs/reference/eframe-accesskit.md)
for the adapter changes.

## Windows 11 ARM64 and Windows Server 2025 x64

The [hosted replay](https://github.com/stokaro/arcforge/actions/runs/47223205697)
used Windows 11 build 26200 on ARM64 and Windows Server 2025 build 26100
on x64 at 96 DPI, with software OpenGL and real DWM captions. The
[replay source](https://github.com/stokaro/arcforge/blob/c870bca364bb41dbbe11ced5ab8cfc8d936ea3fa/scripts/check_windows_toolbar_settings.ps1)
uses Ctrl+, to open Settings and UI Automation's Toggle pattern to open the
Toolbar page. The General page exposed 10 descendants, and the Toolbar
page exposed 32 on both targets. UI Automation identified Text only as a
radio button, Show Files as a checkbox, and Restore defaults as a button.

The replay changes the toolbar with pointer input, closes Settings, and
confirms the workspace toolbar through UI Automation. A new process retains
the chosen toolbar settings. UI Automation opens Toolbar again and invokes
Restore defaults in its 360 × 300 client. The saved settings and the restored
workspace toolbar confirm the reset. Both runs restored the original Windows
input desktop.

| Scene | Window pixels | Windows 11 ARM64 | Windows Server 2025 x64 |
| --- | --- | --- | --- |
| Toolbar page opened through UI Automation | 502 × 532 | [Toolbar page](windows-11-arm64/02-toolbar-settings.png) | [Toolbar page](windows-server-2025-x64/02-toolbar-settings.png) |
| Reopened Toolbar page before UI Automation calls Restore defaults | 362 × 332 | [Compact Settings](windows-11-arm64/06-compact-settings.png) | [Compact Settings](windows-server-2025-x64/06-compact-settings.png) |
| Workspace after UI Automation reset and Escape | 922 × 673 | [Restored workspace](windows-11-arm64/07-restored-toolbar.png) | [Restored workspace](windows-server-2025-x64/07-restored-toolbar.png) |

The Settings footer stays visible at the minimum size. The restored workspace
shows the standard commands, native caption and menu, and empty Inspector.
The [ARM64 report](windows-11-arm64/replay.json) and
[x64 report](windows-server-2025-x64/replay.json) record the named controls,
actions, and saved preferences. Narrator speech remains open in #41.

## Linux Openbox X11

The [hosted replay](https://github.com/stokaro/arcforge/actions/runs/47222912724)
used Ubuntu 24.04 x64 with Mesa software rendering at 96 DPI, Openbox and a
1280 × 900 Xvfb display. The original screenshots include Openbox decorations.
The [replay source](https://github.com/stokaro/arcforge/blob/723d686e965f4f222bc6cfe786677aa9191ff4b1/scripts/check_linux_settings_accessibility.py)
opens Settings with Ctrl+, then uses AT-SPI actions to select Toolbar and
Text only. Escape closes Settings. The workspace retains its active focus and
startup prompt in AT-SPI. Reopen Settings and select Toolbar again through
AT-SPI, then activate Restore defaults. Both label choices were confirmed in
the saved settings. The new native Settings window exposes its own controls.

| Scene | Window pixels | Evidence |
| --- | --- | --- |
| Initial workspace, with the startup prompt in AT-SPI | 1042 × 725 | [Workspace](linux-x11/01-workspace.png) |
| Toolbar page opened through AT-SPI | 502 × 525 | [Toolbar page](linux-x11/02-settings.png) |
| Workspace after Text only and Escape | 1042 × 725 | [Workspace after Settings](linux-x11/03-workspace-after-settings.png) |
| Newly opened Settings after AT-SPI reset | 502 × 525 | [Restored defaults](linux-x11/04-recreated-settings.png) |

The toolbar labels and pane borders are visible in the workspace.
Settings retains the visible command list and reset action at its default
size. The [AT-SPI report](linux-x11/replay.json) records the exposed radio button,
checkbox, and push button roles. These captures cover the empty workspace and Settings on X11.

## GNOME Shell and Plasma on Wayland

Both ARM64 sessions used Mesa software rendering in the light appearance at
scale 1. GNOME Shell 46.0 and Mutter 46.2 ran on Ubuntu 24.04.5 LTS using a
nested Wayland session with Xwayland disabled. Plasma Shell and KWin 6.3.6
ran on Debian 13.8 using KWin's QPainter backend nested inside Weston 14.0.2.
Each unaltered 1600 × 1000 PNG includes the outer 96 DPI Xvfb display. The
workspace and Settings requested 1040 × 700 and 500 × 500 client sizes.

The clean [ARM64 development bundle](https://github.com/stokaro/arcforge/actions/runs/47224193904/artifacts/15783172386)
was built from CI merge checkout `9d3fe5f1ebd298bff4606f4ba4dcc5ae72ce8306`.
Its application and dependencies match `910aefb`. The control used the clean
[main bundle](https://github.com/stokaro/arcforge/commit/5a3b6b365af8184ee7182e9a671bf16663bcc7b6)
from the same revision as the Windows control. Both package digests matched
their build evidence. Each launch used a fresh portable home and no archive.

Start the [nested GNOME session](../gnome-archive-accessibility/README.md#gnome-wayland)
or [nested Plasma session](../plasma-wayland/README.md#reproduction-boundaries) with
AT-SPI enabled. The [Wayland replay](https://github.com/stokaro/arcforge/blob/24e11a4cc73fa0670c134dda6537aa1f7ebe0592/scripts/check_wayland_settings_accessibility.py)
uses the outer display to send Ctrl+, and Escape. It removes `DISPLAY` from
ArcForge and reads the Wayland keyboard-enter and window-destroy messages to
verify focus and window lifetime. The session D-Bus sets `org.a11y.Status`
properties `IsEnabled` and `ScreenReaderEnabled` to true for the probe.

1. Open Settings on the control using the replay's `--expect-missing` option.
   The workspace exposes its startup prompt in AT-SPI, and the Wayland trace
   confirms that Settings has focus. Its visible Toolbar tab is absent from
   AT-SPI.
2. Run the same replay against the fixed bundle. Use the exposed `click`
   action to open Toolbar and select Text only. The saved setting becomes
   `text`. Escape closes the Settings toplevel. The workspace regains Wayland
   keyboard focus and the Settings controls disappear from the AT-SPI tree.
3. Reopen Settings and confirm a fresh toplevel. Select Toolbar and run
   Restore defaults through AT-SPI. The saved setting returns to `automatic`.
   Escape restores workspace focus again.

| Scene | GNOME Shell | Plasma |
| --- | --- | --- |
| Control showing a visible Toolbar tab with no AT-SPI action | [Capture](gnome-wayland/01-control.png) · [Report](gnome-wayland/control.json) | [Capture](plasma-wayland/01-control.png) · [Report](plasma-wayland/control.json) |
| Toolbar page opened through AT-SPI | [Capture](gnome-wayland/02-settings.png) | [Capture](plasma-wayland/02-settings.png) |
| Workspace displaying text-only commands after Escape | [Capture](gnome-wayland/03-workspace-after-settings.png) | [Capture](plasma-wayland/03-workspace-after-settings.png) |
| Roles, actions, two Settings lifetimes and focus restoration | [Report](gnome-wayland/replay.json) | [Report](plasma-wayland/replay.json) |

The toolbar, empty Inspector and settings labels remain readable in both
sessions. The replay verifies a radio button, a checkbox, and the reset
button. The reported reset role is `push button` on Ubuntu and `button` on
Debian. Plasma shows the Settings window title in its server-side caption.
The GNOME capture shows a blank frame caption on both builds, even though
the Wayland client sent both window titles. This also appeared in the
[earlier GNOME archive replay](../gnome-archive-accessibility/README.md#gnome-wayland).
The appearance gap is tracked under [#334](https://github.com/stokaro/arcforge/issues/334). Screen-reader
speech and detached preview accessibility remain open in
[#41](https://github.com/stokaro/arcforge/issues/41).
