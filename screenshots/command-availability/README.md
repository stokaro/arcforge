# Command availability

Help > Find a command… has replaced this dialog (#146). See
[Settings, Activity and Find a Command](../settings-and-activity/README.md#windows).

This window is gone since #146. [Find a Command](../settings-and-activity/README.md)
replaced it on Windows and Linux, and the Help menu's search field does its
work on macOS. The captures show the state before that.

[Windows x64, light appearance](windows/01-command-availability.png).
The whole Win32 dialog is 632 × 497 pixels at 96 DPI. The frame includes
the Windows caption, native scroll bar, and focused read-only field.
The catalog opens at the top with a caret and no text selected.

The replay used Windows Server 2025 on the GitHub-hosted desktop and
`cargo build --locked --target x86_64-pc-windows-msvc -p arcforge`.
The [capture source](https://github.com/stokaro/arcforge/commit/405284b51bb10f710858e82f7e5924c482c2e340)
contains the dialog change and one temporary workflow for the replay.
[Original screenshot and report](https://github.com/stokaro/arcforge/actions/runs/47774210438/artifacts/16038354658)

The [Windows input replay](../../scripts/check_windows_marquee.ps1) opens
**Help > Command availability…** from the native menu with the generated
Outline fixture. Windows UI Automation reads the catalog's document range
and confirms its read-only state and empty initial selection. Ctrl+End
scrolls to line 57, Tab reaches Close, and Escape restores the original
archive window. The same run verifies Open by Path. macOS keeps the
AppKit Settings sheet. Linux keeps the workspace catalog. This capture
covers Windows.
