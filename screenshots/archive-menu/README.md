# File and Archive menus

The commands that work on the open archive have their own Archive menu next to File (#966). File keeps new, open, folders, close, save, rename and move. Before the change File held all of them: on macOS it needed about 1,050 points of height, and a 13-inch MacBook Air has 956.

| Desktop | File | Archive |
| --- | --- | --- |
| macOS 26, AppKit menus | [light](macos/26/light/01-file.png), [dark](macos/26/dark/01-file.png) | [light](macos/26/light/02-archive.png), [dark](macos/26/dark/02-archive.png) |
| Windows Server 2025 x64, Win32 menus | [light](windows/server-2025-x64/light/01-file.png), [dark](windows/server-2025-x64/dark/01-file.png) | [light](windows/server-2025-x64/light/02-archive.png), [dark](windows/server-2025-x64/dark/02-archive.png) |
| Ubuntu 24.04, Openbox X11, ArcForge's own menus | [light](linux/openbox-x11/light/01-file.png), [dark](linux/openbox-x11/dark/01-file.png) | [light](linux/openbox-x11/light/02-archive.png), [dark](linux/openbox-x11/dark/02-archive.png) |

Extract Selected is dimmed on Windows and Linux because no file is selected there. On macOS the folder Porto is selected. Repair Archive and Rebuild Volumes are dimmed because these ZIP archives are intact and in one part.

## Reproduce

The pictures come from GitHub-hosted runners in the run [51278387960](https://github.com/stokaro/arcforge/actions/runs/51278387960). Its source is `e822de57a` plus one commit that adds only the workflow. All screens are at a scale of 1. The macOS and Windows screens are 1,024 × 768, and the pictures show the menu with the window under it. The Linux pictures show the whole 1,600 × 1,000 screen of Xvfb.

- macOS 26.7.3 (25G342), Apple silicon: `scripts/capture_macos_settings_activity.swift` with the packaged application.
- Windows Server 2025 (26100.34034), x64, software OpenGL: `scripts/capture_windows_settings_activity.ps1`.
- Ubuntu 24.04, x64: `scripts/capture_linux_settings_activity.py` inside `scripts/run_linux_desktop_replay.sh`.

Not captured here:

- macOS 15: the runner has no macOS 26 SDK, which the package needs.
- Windows 11 ARM64: the privacy page of Windows Setup covered the desktop of the runner.
- The macOS replay stopped after the menus, at the toolbar's overflow menu: on this screen the window is too narrow for the order of buttons that the script expects.
