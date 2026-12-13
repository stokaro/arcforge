# Narrator reading an archive row and Settings on Windows

The [native check](https://github.com/stokaro/arcforge/actions/runs/48711238117)
ran Narrator on Windows Server 2025 Datacenter 24H2 build 26100.33828 x64
(Narrator 10.0.26100.33296, runner image `win25-vs2026` 20261129.326.1) and
Windows 11 25H2 build 26200.9974 ARM64 (Narrator 10.0.26100.8972,
`win11-vs2026-arm64` 20261127.230.1), with a 1024 × 768 screen at 96 DPI
in light appearance, on a temporary interactive Win32 desktop. The
application is a debug build of `feat/p1-closeout` at
`e945d3403bc277c76e9cb905afda8506102ee294`, whose product sources the job
checked before building. The probe branch commit `3aa75d67` ran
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
4. Tab goes once around the window, back to the checksum pop-up button.
5. Tab enters the archive list at the selected row, Ctrl+1 switches to the List view, Narrator+Tab
   repeats the row, and Ctrl+2 returns to the Outline.
6. The row still has focus and Narrator+Tab repeats it. Tab reaches the
   checksum pop-up button again, Shift+Tab the **File** tab, and Space
   chooses it.
7. Ctrl+Comma opens **ArcForge Settings**, Tab focuses its first control,
   and Narrator+Tab repeats it.
8. Narrator+Alt+X opens Speech recap. UI Automation reads its text back as
   the record of what Narrator spoke.

UI Automation's PositionInSet, SizeOfSet and Level are read through
UIAutomationCore for the focused row; the .NET client does not expose them.

## Result

The check passed on both architectures. The speech was the same except for the
**Narrator updates** window, which came during the replay on x64. The check
requires:

- an Outline row utterance with the row's position among the visible rows,
  its level and "selected", and the same position in PositionInSet and
  SizeOfSet (#688, #698);
- a checksum utterance with "Checksum algorithm", "CRC32" and "collapsed"
  (#665);
- the archive list as one Tab stop right after the location bar's archive
  name, with no column header, row or disclosure button as a further stop,
  and the selected row read with its position as Tab enters the list (#681,
  #703);
- after the Ctrl+1 and Ctrl+2 round trip, the row again with its position
  and "selected", the checksum pop-up button on the Info tab and reachable
  with Tab, and the file on the File tab without "Select an item" (#701).

Speech recap holds, in order (Tab stops between the steps omitted):

- "Narrator reading.zip - ArcForge region, Archive contents, tree" when the
  archive opens (#728), and "Narrator reading.zip - ArcForge region" for the
  title;
- "Workspace speech proof.txt, 1 of 2 level 1, selected" when Down moves
  focus to the row, and again for Narrator+Tab;
- "Inspector tab, File tab item, 1 of 3, selected", "Info tab item, 2 of
  3", then "Checksum algorithm, CRC32, combo box, collapsed", twice;
- around the window, "Resize panel, separator", "Narrator reading.zip,
  button", "Archive contents tree, Workspace speech proof.txt, 1 of 2 level
  1, selected", then "Files check box checked", and for the Files tree "Files
  tree, Downloads, 3 of 3 level 1, expanded, selected";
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
while the view changes; #701 keeps them. At the list's Tab stop the focused
element is the selected `TreeItem`, not the "Archive contents" pane.

The Tab cycle from the checksum pop-up button is:

> Checksum algorithm > Read the complete preview and verify CRC32 > Copy
> CRC32 > Resize panel > Narrator reading.zip > Workspace speech proof.txt >
> Files > Open > Add files > Extract > Delete selected > View > Search
> archive > Inspector > Search Files > Refresh folder > Pin Folder to
> Sidebar > Downloads > Resize panel > File > Info > Hex

The Files tree is one Tab stop, its selected item (#707), and Tab passes over
the menu headings (#710). The last line of the reports, "Vertical", is the name
of another element of the Speech recap window, not speech.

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
[ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/48711238117/artifacts/16487370353)
and [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/48711238117/artifacts/16486312701)
for the original files.

On `ac84fd7c` ([run 48602991915](https://github.com/stokaro/arcforge/actions/runs/48602991915))
every menu heading and every item of the Files pane was a Tab stop.
On `9321e585` ([run 48595964540](https://github.com/stokaro/arcforge/actions/runs/48595964540))
Tab stopped on the archive name twice, the five column headers and both rows
(#703). On `8b1c658c` ([run 48587259166](https://github.com/stokaro/arcforge/actions/runs/48587259166))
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

## Narrator reading the pop-up menus

The [pop-up replay](https://github.com/stokaro/arcforge/actions/runs/49136992285)
used the packaged application from the [six-target CI run](https://github.com/stokaro/arcforge/actions/runs/49122798113),
source `61d49c72a49e03df91ae13ac395087d93bc478e1`. The replay at `c5fade471`
ran on Windows 11 25H2 build 26200.9974 ARM64 and Windows Server 2025
Datacenter 24H2 build 26100.33828 x64. Both were isolated Win32 desktops with
light appearance, a 1024 × 768 screen at 96 DPI, and the CI software OpenGL
driver. Captures include the 962 × 621 DWM window and the overlaid native menu.
Gallery scenes 07 and 08 are replay frames 04 and 06.

The [script](../../scripts/check_windows_narrator_reading.ps1) runs this
replay with `ARCFORGE_NARRATOR_POPUPS=1` through
`scripts/run_windows_native_desktop.ps1 -Check NarratorReading`. It creates
`Narrator reading.zip` with a plain text entry and a second entry whose raw
name can be interpreted as CP437 or CP850.

1. Select the plain text entry and Tab to the Inspector's **Info** tab.
   Open it with Space and Tab to the checksum button. Narrator reads
   “Checksum algorithm, CRC32, combo box, collapsed.”
2. Press Space, then Down to focus the first menu item and Down again to
   reach SHA-256. Narrator reads “CRC32, menu item, checked, 1 of 2” and
   “SHA-256, menu item, 2 of 2.”
3. Press Enter. On returning to the button with Tab, Narrator reads
   “Checksum algorithm, SHA-256, combo box, collapsed.”
4. Tab to **Review filenames…**, press Space, then Tab to **Filename encoding**.
   Narrator reads “Filename encoding, Automatic, combo box, collapsed.”
   Open the pop-up with Space and press Down. Narrator reads
   “Automatic (use filename evidence), menu item, checked, 1 of 13.”
5. Press Escape and verify that focus returns to **Filename encoding** with
   the same value. Activate Cancel and verify that the source ZIP's hash
   is unchanged before opening Speech recap.

| Scene | Windows 11 ARM64 | Windows Server 2025 x64 |
| --- | --- | --- |
| SHA-256 focused in the checksum menu | [07](windows-11-arm64/07-checksum-menu.png) | [07](windows-server-2025-x64/07-checksum-menu.png) |
| The current filename encoding in the native menu | [08](windows-11-arm64/08-filename-encoding-menu.png) | [08](windows-server-2025-x64/08-filename-encoding-menu.png) |
| Speech recap excerpts, OS and focus results | [ARM64](windows-11-arm64/popup-speech.json) | [x64](windows-server-2025-x64/popup-speech.json) |
