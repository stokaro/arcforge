# Concurrent operations

In **Settings → Advanced**, Tab reaches **Concurrent operations**. Automatic
uses half the available processor threads, bounded to one through four.
The limit applies to one window. A lower value lets running jobs finish.
[Queue rules](../../docs/architecture.md#queued-operations) cover answers,
rechecks and conflicting destinations.

These are unedited light appearance captures from two launches on each
desktop. With fresh settings, choose **1**, quit the application, reopen it
with the same settings, confirm **1**, then choose **3**. Each run checked
the saved JSON after both changes. The first column shows keyboard focus
or the open menu. The middle column is the second launch before any change.

| Desktop | Automatic | After restart | New limit |
| --- | --- | --- | --- |
| macOS | ![Automatic on macos](macos/01-automatic.png) | ![Saved value 1 on macos](macos/02-reopened.png) | ![New value 3 on macos](macos/03-three.png) |
| Windows | ![Automatic on windows](windows/01-automatic.png) | ![Saved value 1 on windows](windows/02-reopened.png) | ![New value 3 on windows](windows/03-three.png) |
| Linux | ![Automatic on linux](linux/01-automatic.png) | ![Saved value 1 on linux](linux/02-reopened.png) | ![New value 3 on linux](linux/03-three.png) |

## What the captures show

- [macOS 26.7.3, Apple silicon](https://github.com/stokaro/arcforge/actions/runs/50842218079/job/156917089274).
  The release app uses an AppKit pop-up. The blue ring surrounds the
  focused control. The value and explanation fit on separate lines in the
  grouped form. Quartz sent Command-Comma, arrow keys, Tab, Space and
  Return. The desktop was 1024 × 768 points at 1×. The 800 × 540 capture
  includes the window controls. This run does not cover Retina.
- [Windows Server 2025 24H2, x64](https://github.com/stokaro/arcforge/actions/runs/50842694342/job/156918748753).
  Win32 reports the name **Concurrent operations** and the values
  **Automatic** and **1** on focus. The cue stays inside the combo box.
  SendInput used Ctrl+Comma, keyboard navigation to Advanced, Tab,
  Alt+Down, Home, arrows and Enter. These are 755 × 538 window frames
  including the title bar on a 1024 × 768 desktop at 96 DPI.
- [Ubuntu 24.04.5, x86-64](https://github.com/stokaro/arcforge/actions/runs/50842694342/job/156918748466).
  These are full 1600 × 1000 X11 desktops at 1× under Openbox, including
  window decorations. Ctrl+Comma opens Settings, Tab reaches the named
  control and Return opens its menu. All five choices fit. The existing
  Linux Settings window remains drawn by the app. The menu and archive
  window stay visible in the frame. AT-SPI confirms the first and restored
  values. This run does not establish Wayland behavior.

The captions, control boundaries and hints are readable at the recorded
sizes. The surrounding pages keep their existing density. These checks
exercise Settings. See the [workspace](../queued-operations/README.md) for
simultaneous jobs and [Activity](../settings-and-activity/README.md) for
reporting and Stop.

## Repeat the checks

Use a disposable desktop with the synthetic ZIPs made by the existing
settings observers. Set `ARCFORGE_CAPTURE_CONCURRENCY=1` and use the light
appearance. The observers require access to test settings, input and pixels.

- The [Mac and Windows binaries](https://github.com/stokaro/arcforge/actions/runs/50838821070)
  came from `8a925cfc1b68bbb427b0e564775c6a72a488eacc`, with application sources
  at `97891f254`. The first Linux build found an unrelated test
  comparing forms before the helper lookup settled.
  [The Linux build](https://github.com/stokaro/arcforge/actions/runs/50840377447)
  at `1267e9b26c75db6c4071149eb8529078732e4430` includes
  [the test fix](https://github.com/stokaro/arcforge/commit/2bb52c61b2024e1d81a89bc5bc9f8eeaba2df7fb). Windows used the native capture debug binary
  with the test display driver. Linux used the regular debug binary.
- The [macOS run](https://github.com/stokaro/arcforge/blob/067bf01f1c588ec95d88cc399984dd3a2ba3d7e3/.github/workflows/probe-operation-controls.yml)
  compiled [the Swift observer](../../scripts/capture_macos_settings_activity.swift).
  The initial Windows and Linux jobs needed the staged driver directory
  and X11 tools. [The second run](https://github.com/stokaro/arcforge/blob/7bfd270aae2906f80052382c3528cb21d001bac3/.github/workflows/probe-operation-controls.yml)
  used [the Windows observer](../../scripts/capture_windows_settings_activity.ps1)
  and [the Linux observer](../../scripts/capture_linux_settings_activity.py) with the
  same binaries. Each job checked the build revision before opening the app.
- Files in each folder come from `01-focused` (Linux uses `01-menu`),
  `02-advanced` and `02-chosen`, in that order. The Mac originals also have
  the suffix `-light`. The later scheduler change in `59ebe8ba1` affects
  path rechecks during a limit change. It does not change the controls.
