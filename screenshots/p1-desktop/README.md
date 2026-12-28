# Archive windows and short forms

## Windows x64, native light appearance

These are unedited desktop captures including the operating system frame. The
[Windows 2025 x64 job](https://github.com/stokaro/arcforge/actions/runs/52291722471/job/161716652379)
built commit `6db5db392` with the base branch, merge
`7d1f64dd609dc59f92b3a4a71fc96df4289d464b`. The process ran on Windows
10.0.26100 at 96 DPI (100%). The top level class was
`WinUIDesktopWin32WindowClass`. The debug build used the same staged Windows
App SDK files as packaging.

Reproduce on a disposable hosted desktop with
[Windows archive workspace](../../.github/workflows/windows-workspace.yml) and
[the input script](../../scripts/check_windows_workspace.ps1). The script
creates Field notes.zip with two text files, a CSV and a Photos folder.
It reads the named rows in the accessibility tree before using the mouse.

| Open the archive | Click More commands |
| --- | --- |
| ![Four items and their sizes in the archive](windows-x64/01-archive.png) | ![The command groups in the flyout](windows-x64/02-more.png) |

The 754 × 512 window leaves room for four readable columns at this width.
The icon column, disclosure area and row labels stay clear of the command bar.
Search is in the title bar. The navigation pane collapses to icons, with the
archive marked by a blue strip. The flyout extends the capture to 788 × 512.
The Inspector is absent in this revision.

| Press Ctrl+N | Choose More options |
| --- | --- |
| ![New archive with the default name selected](windows-x64/03-new-archive.png) | ![The Files page with the six steps](windows-x64/04-files.png) |
| Choose Fewer options | Cancel, select Agenda.txt and choose Settings |
| ![The name is selected again](windows-x64/05-short-again.png) | ![General settings in the same window](windows-x64/06-settings.png) |

The 842 × 613 New archive window uses native dialog controls. Starting
with no files keeps the source list open for adding files. The archive name
receives focus. The purpose and password controls fit above the bottom
buttons. After changing pages the heading, table and button labels repaint
without remnants of the other form. General settings replace the workspace
in the same window. Labels above the wide controls avoid clipping.

The capture run stopped **after** the Settings picture when the UI Automation
client could not focus a combo box. The run also exposed insufficient space
above the footer of the expanded extraction dialog. The later interaction and
geometry checks cover those cases. These frames do not establish high contrast,
live scaling, Narrator output or the Windows 11 comparison.
