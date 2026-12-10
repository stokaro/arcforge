# Narrator reading an archive row and Settings on Windows

The [native check](https://github.com/stokaro/arcforge/actions/runs/48595964540)
ran Narrator on Windows Server 2025 Datacenter 24H2 build 26100.33828 x64
(Narrator 10.0.26100.33296, runner image `win25-vs2026` 20261129.326.1) and
Windows 11 25H2 build 26200.9974 ARM64 (Narrator 10.0.26100.8972,
`win11-vs2026-arm64` 20261127.230.1), with a 1024 × 768 screen at 96 DPI
in light appearance, on a temporary interactive Win32 desktop. The
application is a debug build of `p1/accessibility` at
`9321e5856c5dc9524c4292d94ab803bed8b05b51`, whose product sources the job
checked before building. The probe branch commit `7d0daf9a` ran
[the check](../../scripts/check_windows_narrator_reading.ps1) through
`scripts/run_windows_native_desktop.ps1 -Check NarratorReading`.

## Reproduction

The check starts Narrator, closes Narrator's own **Narrator updates**
window whenever it appears, and opens `Narrator reading.zip` with
`Workspace speech proof.txt` and `Zipped notes.txt` in a 960 × 620 client.
It waits up to 30 seconds for the updates window before the first reading;
on x64 in run 48592984829 Narrator read nothing before that window came.
Keyboard input then:

1. Narrator+T reads the window title.
2. Down selects `Workspace speech proof.txt`, which also takes UI Automation
   focus; Narrator+Tab repeats the current item.
3. Tab reaches the Inspector **Info** tab, Space chooses it, Tab moves to
   the checksum pop-up button, and Narrator+Tab repeats it.
4. Tab returns to the row, Ctrl+1 switches to the List view, Narrator+Tab
   repeats the row, and Ctrl+2 returns to the Outline.
5. Tab returns to the row and Narrator+Tab repeats it. Tab reaches the
   checksum pop-up button again, Shift+Tab the **File** tab, and Space
   chooses it.
6. Ctrl+Comma opens **ArcForge Settings**, Tab focuses its first control,
   and Narrator+Tab repeats it.
7. Narrator+Alt+X opens Speech recap. UI Automation reads its text back as
   the record of what Narrator spoke.

UI Automation's PositionInSet, SizeOfSet and Level are read through
UIAutomationCore for the focused row; the .NET client does not expose them.

## Result

The check passed on both architectures, with the same speech. It requires:

- an Outline row utterance with the row's position among the visible rows,
  its level and "selected", and the same position in PositionInSet and
  SizeOfSet (#688, #698);
- a checksum utterance with "Checksum algorithm", "CRC32" and "collapsed"
  (#665);
- after the Ctrl+1 and Ctrl+2 round trip, the row again with its position
  and "selected", the checksum pop-up button on the Info tab and reachable
  with Tab, and the file on the File tab without "Select an item" (#701).

Speech recap holds, in order (Tab stops between the steps omitted):

- "Narrator reading.zip - ArcForge region" for the title;
- "Archive contents tree, Workspace speech proof.txt, 1 of 2 level 1,
  selected" when Down moves focus to the row, and "Workspace speech
  proof.txt, 1 of 2 level 1, selected" for Narrator+Tab;
- "Inspector tab, File tab item, 1 of 3, selected", "Info tab item, 2 of
  3", then "Checksum algorithm, CRC32, combo box, collapsed", twice;
- after Ctrl+1, "Workspace speech proof.txt disabled." while the view
  changes, then "Workspace speech proof.txt, 1 of 2, selected" in the List
  view;
- after Ctrl+2, "Workspace speech proof.txt disabled." again, then
  "Workspace speech proof.txt, 1 of 2 level 1, selected" and "Checksum
  algorithm, CRC32, combo box, collapsed";
- "ArcForge Settings dialog, General tab item, 1 of 2, selected";
- "Archive filename fallback, Automatic (use filename evidence), combo box,
  collapsed, Alt+ f", twice.

UI Automation reports the focused Outline row as a `TreeItem` with
PositionInSet 1, SizeOfSet 2 and Level 1, the List view row as a
`ListItem` with 1, 2 and Level 0, and the checksum control as a
`ComboBox` named "Checksum algorithm" with the value "CRC32" and the state
Collapsed. The "disabled" announcements come from the rows being disabled
while the view changes; #701 keeps them. Narrator also reads the five
column headers and every row as separate Tab stops (#703). On both
architectures the recap ends with a lone "Vertical", spoken while Speech
recap opened; the run does not show where it came from.

| Scene | Windows 11 ARM64 | Windows Server 2025 x64 |
| --- | --- | --- |
| Row selected and focused after Down | [01](windows-11-arm64/01-row-focus.png) | [01](windows-server-2025-x64/01-row-focus.png) |
| Checksum pop-up button focused on the Info tab | [02](windows-11-arm64/02-checksum-focus.png) | [02](windows-server-2025-x64/02-checksum-focus.png) |
| Row in the List view | [03](windows-11-arm64/03-list-row-focus.png) | [03](windows-server-2025-x64/03-list-row-focus.png) |
| File tab after the round trip | [04](windows-11-arm64/04-round-trip-inspector.png) | [04](windows-server-2025-x64/04-round-trip-inspector.png) |
| Settings with the fallback combo box focused | [05](windows-11-arm64/05-settings-focus.png) | [05](windows-server-2025-x64/05-settings-focus.png) |
| Narrator Speech recap | [06](windows-11-arm64/06-speech-recap.png) | [06](windows-server-2025-x64/06-speech-recap.png) |

The workspace captures are its 962 × 621 DWM frame, Settings 520 × 437 and
Speech recap 642 × 491, all with native chrome. The
[ARM64 report](windows-11-arm64/narrator.json) and
[x64 report](windows-server-2025-x64/narrator.json) hold the full recap
text, the focused elements and the dismissed Narrator window. See the
[ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/48595964540/artifacts/16429172679)
and [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/48595964540/artifacts/16430101283)
for the original files.

On `8b1c658c` ([run 48587259166](https://github.com/stokaro/arcforge/actions/runs/48587259166))
the first of the two rows read "6 of 7", because the column headers counted
as its siblings (#698). On `cfad2ae9`
([run 48567708641](https://github.com/stokaro/arcforge/actions/runs/48567708641))
Narrator read the row by name only, "Workspace speech proof.txt", with no role or selected state. On
`ae347448` ([run 48560167851](https://github.com/stokaro/arcforge/actions/runs/48560167851))
the row kept no UI Automation focus, so Narrator never read it, and it read
the Settings tab as "General, button, on".

Speech recap is Narrator's own transcript, not audio. Whether the spoken
output is understandable, and Narrator in scan mode or with a braille
display, remain manual checks.
