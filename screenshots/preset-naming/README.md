# Naming new archives with a preset

The **Weekly** preset starts with no naming rule. The faint `Weekly-{name}`
on the left is a hint. In **Settings → Presets → Weekly → General**, Tab
to **Name pattern**, type `Weekly-{name}-final` and Tab out. The editor on
the right shows the saved value. The [preset guide](../../docs/presets.md)
explains how the input supplies the middle of the name.

| System | Focus in the empty field | After leaving the field |
| --- | --- | --- |
| macOS | ![Empty Name pattern text field with an AppKit focus ring](macos/01-open.png) | ![Full pattern in General on macOS](macos/02-edited.png) |
| Windows | ![Keyboard focus in the Windows edit control](windows/01-open.png) | ![Saved pattern in the Windows dialog](windows/02-edited.png) |
| Linux | ![Focus in the right-hand preset window on X11](linux/01-open.png) | ![Saved pattern under Archives on Linux](linux/02-edited.png) |

## What changed on disk

The keyboard replay then changed [Compression threads](../writer-settings/README.md)
from 2 to 3. Each desktop saved a version 2 preset with the full pattern, a
64 KiB dictionary limit and 8 MiB solid blocks at level 4. The command line
exported that preset, imported it in a fresh settings directory and checked
the actual archives against its dry run.

| Selection in Field Notes | File created beside it |
| --- | --- |
| chapter.txt | Weekly-chapter.txt-final.7z |
| chapter.txt and image.txt | Weekly-Field Notes-final.7z |

Both archives passed `afc test`. A second attempt at each name failed,
left the file byte for byte intact and added no numbered output.

## Capture details

The six original images use light appearance. Each editor shows the rule
and help at the system's normal scale. The title bar is included.

- [macOS 26.7.3, Apple silicon](https://github.com/stokaro/arcforge/actions/runs/50865229975/job/156997378016).
  AppKit window at 800 × 540 on a 1024 × 768 point display at 1×. The
  focus ring moves to Search. This run does not cover Retina.
- [Windows Server 2025 24H2, x64](https://github.com/stokaro/arcforge/actions/runs/50864410246/job/156994483261).
  Win32 window at 755 × 538, 96 DPI, 1024 × 768 desktop. Tab reaches Close.
- [Ubuntu 24.04, x86-64](https://github.com/stokaro/arcforge/actions/runs/50862265306/job/156986950416).
  Full 1600 × 1000 X11 desktop at 1× with Openbox decorations. The existing
  app-drawn Settings form elides the long list summary on the left. The
  right-hand window shows the entire rule. The workspace stays behind both.

## Repeat the check

1. Use the [Mac and Linux packages](https://github.com/stokaro/arcforge/actions/runs/50860536683)
   from `c2387c55021521a34ffd91274184a9b461170bc3` or the
   [Windows packages](https://github.com/stokaro/arcforge/actions/runs/50862799353)
   from `7ae5eb12ebf87202ec4b91b1dc447cca8fa953ee`. The latter corrects a test
   comparing a Windows path with its canonical spelling. The application's
   writer and preset code is the same in these builds.
2. Run `python3 scripts/verify_preset_naming.py prepare AFC WORK` with a
   packaged CLI and a new directory. This imports [Weekly](../../tests/fixtures/7z-writer-settings.json)
   with the destination set to **Beside the first chosen item**.
3. Set `ARCFORGE_CAPTURE_NAMING=1`, `ARCFORGE_CAPTURE_APPEARANCE=light`
   and `ARCFORGE_CAPTURE_WRITER` to the absolute path of `WORK/edit/settings.json`.
   Use the [macOS](../../scripts/capture_macos_settings_activity.swift),
   [Windows](../../scripts/capture_windows_settings_activity.ps1) or
   [Linux](../../scripts/capture_linux_settings_activity.py) driver as in
   [the writer replay](../writer-settings/README.md#replay).
4. Run `python3 scripts/verify_preset_naming.py check AFC WORK REPORT`
   with the resulting `report.json` on macOS, `replay.json` on Windows
   or `flow/replay.json` on Linux. The [verifier](../../scripts/verify_preset_naming.py)
   checks the saved settings and both output files.
