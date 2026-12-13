# Select by filter and presets on Windows

Select by Filter (#51, #47), presets (#48) and the actions afterward (#64) in
the real application, with the keyboard, in light and dark.

Windows Server 2025 Datacenter 24H2 x64, build 26100.33828 (runner image
`win25-vs2026 20261207.335.1`), 1024 × 768 at 96 DPI. A debug build of
`e4279753` with `cargo build --locked --target x86_64-pc-windows-msvc -p
arcforge --features native-capture` and Mesa's software OpenGL. The archive
window has a client area of 980 × 640. The frames are cut from the desktop: they
have the window frames of the system, and where a menu is taller than the
window, a part of the desktop too. ArcForge's own appearance was light and dark.

[`capture_windows_filters_presets.ps1`](../../../scripts/capture_windows_filters_presets.ps1)
makes them, with keys only, in [this
run](https://github.com/stokaro/arcforge/actions/runs/48842588031).

Every run makes its own files: `Field notes.zip` with 15 entries, two filters,
three presets, and a program that copies a new archive to a folder named Server.
That folder does not exist at first, so the program fails with "The server is
not connected." The script makes the folder and chooses Try again.

| Scene | Pictures |
| --- | --- |
| Edit > Select by filter… | [light](light/01-edit-menu.png), [dark](dark/01-edit-menu.png) |
| A new filter. The actions are off until the rule has a value | [light](light/02-filter-new.png), [dark](dark/02-filter-new.png) |
| "harbor" in the field, which still has the keyboard, and the eight files it takes | [light](light/03-filter-typed.png), [dark](dark/03-filter-typed.png) |
| A saved filter with one rule and two exceptions | [light](light/04-filter-saved.png), [dark](dark/04-filter-saved.png) |
| The same filter with another path: Start over and Save changes are on | [light](light/05-filter-changed.png), [dark](dark/05-filter-changed.png) |
| A value that nothing matches | [light](light/06-filter-takes-nothing.png), [dark](dark/06-filter-takes-nothing.png) |
| The archive after Select | [light](light/07-filter-selected.png), [dark](dark/07-filter-selected.png) |
| Settings > Filters | [light](light/08-settings-filters.png), [dark](dark/08-settings-filters.png) |
| Settings > Presets | [light](light/09-settings-presets.png), [dark](dark/09-settings-presets.png) |
| A preset from another computer: General | [light](light/10-preset-general.png), [dark](dark/10-preset-general.png) |
| Format | [light](light/11-preset-format.png), [dark](dark/11-preset-format.png) |
| Files | [light](light/12-preset-files.png), [dark](dark/12-preset-files.png) |
| Afterward, before its program is allowed | [light](light/13-preset-programs-to-allow.png), [dark](dark/13-preset-programs-to-allow.png) |
| Afterward, with the program allowed and selected | [light](light/14-preset-afterward.png), [dark](dark/14-preset-afterward.png) |
| File > Extract with preset | [light](light/15-extract-with-preset.png), [dark](dark/15-extract-with-preset.png) |
| The extraction with the choices and the note of the preset | [light](light/16-extraction-form.png), [dark](dark/16-extraction-form.png) |
| One file was skipped, so the archive was not moved | [light](light/17-archive-stays.png), [dark](dark/17-archive-stays.png) |
| File > New archive with preset | [light](light/18-new-archive-with-preset.png), [dark](dark/18-new-archive-with-preset.png) |
| A new archive with the preset, before items are added | [light](light/19-choose-items.png), [dark](dark/19-choose-items.png) |
| The review names the filter, the folder and what follows | [light](light/20-creation-review.png), [dark](dark/20-creation-review.png) |
| The program failed. Try again does only what was not done | [light](light/21-action-failed.png), [dark](dark/21-action-failed.png) |
| The archive after Try again | [light](light/22-actions-done.png), [dark](dark/22-actions-done.png) |
| Activity: the actions that were done | [light](light/23-activity-afterward.png), [dark](dark/23-activity-afterward.png) |
| Activity: the actions that failed before | [light](light/24-activity-afterward-failed.png), [dark](dark/24-activity-afterward-failed.png) |

`replay.json` beside the frames ([light](light/replay.json),
[dark](dark/replay.json)) has the keys of each step and the control that has the
focus after it, from Microsoft Active Accessibility in the Win32 windows and
from UI Automation in the archive window.

- The same letters in the Value field give the same four lists as on macOS, and
  the caret stays.
- The list of rules starts at its first line, and all five lines are in view
  (#791).
- The report that the archive stays has only an OK button, and it opens (#802).
- The archive, `Summary.txt` and the copy on the server are where they are on
  macOS.

The questions stay light, because Windows has no dark task dialog. The
extraction form is dark (#804). The panels for files have the appearance of the
system, which was light. Other display scales, Windows 11 and a real input
method were not captured for this topic.
