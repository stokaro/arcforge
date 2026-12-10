# Narrator reading an archive row and Settings on Windows

The [native check](https://github.com/stokaro/arcforge/actions/runs/48587259166)
ran Narrator on Windows Server 2025 Datacenter 24H2 build 26100.33828 x64
(Narrator 10.0.26100.33296, runner image `win25-vs2026` 20261129.326.1) and
Windows 11 25H2 build 26200.9974 ARM64 (Narrator 10.0.26100.8972,
`win11-vs2026-arm64` 20261127.230.1), with a 1024 × 768 screen at 96 DPI
in light appearance, on a temporary interactive Win32 desktop. The
application is a debug build of `p1/accessibility` at
`8b1c658cd66aebc01d6ada32303efff354cd10f4`, whose product sources the job
checked before building. The probe branch commit `a1b276ea` ran
[the check](../../scripts/check_windows_narrator_reading.ps1) through
`scripts/run_windows_native_desktop.ps1 -Check NarratorReading`.

## Reproduction

The check starts Narrator, closes Narrator's own **Narrator updates**
window when it appears, and opens `Narrator reading.zip` with
`Workspace speech proof.txt` and `Zipped notes.txt` in a 960 × 620 client.
Keyboard input then:

1. Narrator+T reads the window title.
2. Down selects `Workspace speech proof.txt`, which also takes UI Automation
   focus; Narrator+Tab repeats the current item.
3. Ctrl+Comma opens **ArcForge Settings**, Tab focuses its first control,
   and Narrator+Tab repeats it.
4. Narrator+Alt+X opens Speech recap. UI Automation reads its text back as
   the record of what Narrator spoke.

## Result

The check passed on both architectures. It requires one Speech recap
utterance that names the row and says "selected"; `heard.row_lines` in each
report lists the utterances that name the row. Speech recap holds, in
order:

- "Narrator reading.zip - ArcForge region" for the title;
- "Previewed 39 bytes · CRC32 verified", the Inspector's status for the
  selected file;
- "Archive contents tree, Workspace speech proof.txt, 6 of 7 level 1,
  selected" when Down moves focus to the row, and "Workspace speech
  proof.txt, 6 of 7 level 1, selected" for Narrator+Tab;
- the text of Narrator's own **Narrator updates** window, which the check
  closes; on x64, Narrator then reads the workspace again as "Narrator
  reading.zip - ArcForge region, Archive contents tree, Workspace speech
  proof.txt, 6 of 7 level 1, selected";
- "Workspace speech proof.txt disabled." as the modal Settings dialog
  disables the archive window (x64);
- "ArcForge Settings dialog, General tab item, 1 of 2, selected";
- "Archive filename fallback, Automatic (use filename evidence), combo box,
  collapsed, Alt+ f", twice.

Narrator now reads the row's container, position, level and selected state
(#688). The position is wrong: the archive has two files, but the tree's
column headers count as the row's siblings, so the first row is "6 of 7"
(#698). On ARM64 the recap ends with a lone "Vertical", spoken while Speech
recap opened; the run does not show where it came from.

| Scene | Windows 11 ARM64 | Windows Server 2025 x64 |
| --- | --- | --- |
| Row selected and focused after Down | [01](windows-11-arm64/01-row-focus.png) | [01](windows-server-2025-x64/01-row-focus.png) |
| Settings with the fallback combo box focused | [02](windows-11-arm64/02-settings-focus.png) | [02](windows-server-2025-x64/02-settings-focus.png) |
| Narrator Speech recap | [03](windows-11-arm64/03-speech-recap.png) | [03](windows-server-2025-x64/03-speech-recap.png) |

The workspace capture is its 962 × 621 DWM frame, Settings 520 × 437 and
Speech recap 642 × 491, all with native chrome. The
[ARM64 report](windows-11-arm64/narrator.json) and
[x64 report](windows-server-2025-x64/narrator.json) hold the full recap
text, the focused elements and the dismissed Narrator window. See the
[ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/48587259166/artifacts/16425938601)
and [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/48587259166/artifacts/16426061146)
for the original files.

On `cfad2ae9` ([run 48567708641](https://github.com/stokaro/arcforge/actions/runs/48567708641)) Narrator read the row by
name only, "Workspace speech proof.txt", with no role or selected state. On
`ae347448` ([run 48560167851](https://github.com/stokaro/arcforge/actions/runs/48560167851))
the row kept no UI Automation focus, so Narrator never read it, and it read
the Settings tab as "General, button, on".

Speech recap is Narrator's own transcript, not audio. Whether the spoken
output is understandable, and Narrator in scan mode or with a braille
display, remain manual checks.
