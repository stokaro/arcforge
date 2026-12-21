# Editing a 7z preset

In **Settings → Presets**, open **Weekly** and select **Format**. The first
image on each desktop shows the saved choices. Tab to **Compression threads**
and select **3**. The second image shows the new setting. Each replay read
the settings file back and checked that the level stayed at 4, Solid stayed
on, the dictionary limit stayed at 64 KiB and the block size stayed at 8 MiB.
This setting changes a compression stream. [Concurrent operations](../operation-limits/README.md)
controls the number of jobs a window can run at once.

| Platform | Two threads on open | Three threads after the keyboard edit |
| --- | --- | --- |
| macOS | ![Initial 7z settings in AppKit](macos/01-open.png) | ![Three threads selected in AppKit](macos/02-edited.png) |
| Windows | ![Initial 7z settings in the Windows editor](windows/01-open.png) | ![Three threads selected in Windows](windows/02-edited.png) |
| Linux | ![Initial 7z settings in the Linux editor](linux/01-open.png) | ![Three threads selected on Linux](linux/02-edited.png) |

## What the captures show

- [macOS 26.7.3 on Apple silicon](https://github.com/stokaro/arcforge/actions/runs/50860177845/job/156979646579).
  AppKit groups the pop-up buttons under Format. Space opens the focused
  pop-up and Down, Return chooses the next count. The labels, units and
  descriptions fit in the 800 × 540 window including the title bar on a
  1024 × 768 point desktop at 1×. This run does not cover Retina.
- [Windows Server 2025 24H2 on x64](https://github.com/stokaro/arcforge/actions/runs/50857486552/job/156970176813).
  The Win32 editor uses aligned combo boxes. The thread and block explanations
  wrap below their controls without overlapping the next row or the Close
  button. The 755 × 538 window frames include the title bar on a 1024 × 768
  desktop at 96 DPI.
- [Ubuntu 24.04.5 on x86-64](https://github.com/stokaro/arcforge/actions/runs/50857486552/job/156970177300).
  These are full 1600 × 1000 X11 desktops at 1× under Openbox with window
  decorations. The existing app-drawn Linux Settings form shows the focused
  count in the right window. The short Sets column on the left elides the
  long summary. The editor shows each value in full. The archive window
  remains behind the two forms.

## Replay

The original light appearance captures used the [packaged builds](https://github.com/stokaro/arcforge/actions/runs/50855761528)
from `edeb85e87cc8861147e8e5decab6aa1542ea9c00`. The app, crates, vendor sources and lockfile match
`1f056ae666adc8963014666565b2e13af739d3c5`. The replays used the same
[isolated settings file](../../tests/fixtures/7z-writer-settings.json) and scripts as the latter revision.

Use a fresh desktop test account with the prerequisites in the
[native capture guide](../../docs/native-captures.md). Set
`ARCFORGE_CAPTURE_WRITER` to the absolute path of the fixture and
`ARCFORGE_CAPTURE_APPEARANCE` to `light`. Use a new output directory.

- Compile [the Mac observer](../../scripts/capture_macos_settings_activity.swift) with `swiftc` and pass the
  release app bundle and the output directory.
- Run [the Windows observer](../../scripts/capture_windows_settings_activity.ps1) with
  `-Application <path-to-arcforge.exe> -Output <directory> -Appearance light`.
- Run [the Linux launcher](../../scripts/run_linux_desktop_replay.sh)
  with `x11 <absolute-executable> <directory> <source-commit> capture_linux_settings_activity.py`
  for [the keyboard replay](../../scripts/capture_linux_settings_activity.py).

The [archive checks](../../docs/verification/creation-settings.md) verify the written data with a separate reader.
