# Narrator reading an archive row and Settings on Windows

The [native check](https://github.com/stokaro/arcforge/actions/runs/48560167851)
ran Narrator on Windows Server 2025 Datacenter 24H2 build 26100.33828 x64
(Narrator 10.0.26100.33296, runner image `win25-vs2026` 20261129.326.1) and
Windows 11 25H2 build 26200.9974 ARM64 (Narrator 10.0.26100.8972,
`win11-vs2026-arm64` 20261127.230.1), with a 1024 × 768 screen at 96 DPI
in light appearance, on a temporary interactive Win32 desktop. The
application is the clean `ae347448bb4a74c439ee18955ee8c84e77d9f79e` package
from [CI run 48546427509](https://github.com/stokaro/arcforge/actions/runs/48546427509);
the probe branch commit `f6e1dbb5` ran
[the check](../../scripts/check_windows_narrator_reading.ps1) through
`scripts/run_windows_native_desktop.ps1 -Check NarratorReading`.

## Reproduction

The check starts Narrator, closes Narrator's own **Narrator updates**
window when it appears, and opens `Narrator reading.zip` with
`Workspace speech proof.txt` and `Zipped notes.txt` in a 960 × 620 client.
Keyboard input then:

1. Narrator+T reads the window title.
2. Down selects `Workspace speech proof.txt`; Narrator+Tab repeats the
   current item.
3. Ctrl+Comma opens **ArcForge Settings**, Tab focuses its first control,
   and Narrator+Tab repeats it.
4. Narrator+Alt+X opens Speech recap. UI Automation reads its text back as
   the record of what Narrator spoke.

## Result

| Check | ARM64 | x64 |
| --- | --- | --- |
| Window title spoken ("Narrator reading.zip - ArcForge region") | heard | heard |
| Down selects the archive row | yes | yes |
| UI Automation focus on the selected row | no, it stays on the window | no, it stays on the window |
| Row name spoken | not heard | not heard |
| Settings control spoken | heard, "General, button, on" | heard, "General, button, on" |

The check reports failure because the row was never focused, so Narrator
had nothing to read for it: after Down and Narrator+Tab the recap holds
only the window region and an empty item. The Settings tab is read as a
toggle button that is on, not as a selected tab (#677).

| Scene | Windows 11 ARM64 | Windows Server 2025 x64 |
| --- | --- | --- |
| Row selected after Down | [01](windows-11-arm64/01-row-focus.png) | [01](windows-server-2025-x64/01-row-focus.png) |
| Settings with General focused | [02](windows-11-arm64/02-settings-focus.png) | [02](windows-server-2025-x64/02-settings-focus.png) |
| Narrator Speech recap | [03](windows-11-arm64/03-speech-recap.png) | [03](windows-server-2025-x64/03-speech-recap.png) |

The workspace capture is its 962 × 621 DWM frame, Settings 502 × 532 and
Speech recap 642 × 491, all with native chrome. The
[ARM64 report](windows-11-arm64/narrator.json) and
[x64 report](windows-server-2025-x64/narrator.json) hold the recap text,
the focused elements and the dismissed Narrator window. On ARM64 the recap
also contains the text of Narrator's update window, which Narrator read
before the check closed it. See the
[ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/48560167851/artifacts/16413626162)
and [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/48560167851/artifacts/16413660350)
for the original files.

Speech recap is Narrator's own transcript, not audio. Whether the spoken
output is understandable, and Narrator in scan mode or with a braille
display, remain manual checks.
