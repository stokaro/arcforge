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
checkbox, and push button roles. These captures cover the empty workspace
and Settings on X11. Wayland Settings and screen-reader speech remain open
in [#41](https://github.com/stokaro/arcforge/issues/41).
