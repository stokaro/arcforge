# Select by Filter and presets on macOS

Select by Filter (#51, #47), presets (#48) and the actions afterward (#64) in
the real application, with the keyboard, in light and dark.

macOS 26.7.2 (25G332, image `macos26 20261130.0538.1`) and macOS 15.8.3 (24H241,
image `macos15 20261207.0585.1`) on ARM64 GitHub-hosted runners, with the
release package of `d27bffd3` (`cargo xtask package --target
aarch64-apple-darwin`, Xcode 26.3). The display is a virtual one of 1480 × 960
points at 2×, from `scripts/probe_macos_retina_display.m` with an addition that
makes it the main display. The filter window is 640 × 772 points (640 × 768 on
macOS 15), Settings and the window of a preset are 800 × 540, Activity is 720 ×
512 (720 × 508 on macOS 15) and the archive window 1280 × 800. Window pictures
have the title bar of the system and no shadow. The menus are parts of the
desktop. The appearance of the system was light or dark, and ArcForge followed
it.

[`capture_macos_filters_presets.swift`](../../../scripts/capture_macos_filters_presets.swift)
makes them and runs only on a GitHub-hosted Mac. It uses the keyboard, and the
accessibility action where a step of `report.json` says so. The pictures of both
systems are from [one
run](https://github.com/stokaro/arcforge/actions/runs/48827825563).
`source_commit` in `report.json` is the commit of that run, which only adds its
workflow.

Every run makes its own files: `Field notes.zip` with 15 entries, two filters,
three presets, and a program that copies a new archive to a folder named Server.
That folder does not exist at first, so the program fails with "The server is
not connected." The script makes the folder and chooses Try Again.

| Scene | macOS 26 | macOS 15 |
| --- | --- | --- |
| Edit > Select by Filter… | [light](26/light/01-edit-menu.png), [dark](26/dark/01-edit-menu.png) | [light](15/light/01-edit-menu.png), [dark](15/dark/01-edit-menu.png) |
| A new filter. The actions are off until the rule has a value | [light](26/light/02-filter-new.png), [dark](26/dark/02-filter-new.png) | [light](15/light/02-filter-new.png), [dark](15/dark/02-filter-new.png) |
| "harbor" in the field, which still has the keyboard, and the eight files it takes | [light](26/light/03-filter-typed.png), [dark](26/dark/03-filter-typed.png) | [light](15/light/03-filter-typed.png), [dark](15/dark/03-filter-typed.png) |
| A saved filter with one rule and two exceptions | [light](26/light/04-filter-saved.png), [dark](26/dark/04-filter-saved.png) | [light](15/light/04-filter-saved.png), [dark](15/dark/04-filter-saved.png) |
| The same filter with another path: Start Over and Save Changes are on | [light](26/light/05-filter-changed.png), [dark](26/dark/05-filter-changed.png) | [light](15/light/05-filter-changed.png), [dark](15/dark/05-filter-changed.png) |
| A value that nothing matches | [light](26/light/06-filter-takes-nothing.png), [dark](26/dark/06-filter-takes-nothing.png) | [light](15/light/06-filter-takes-nothing.png), [dark](15/dark/06-filter-takes-nothing.png) |
| The archive after Select | [light](26/light/07-filter-selected.png), [dark](26/dark/07-filter-selected.png) | [light](15/light/07-filter-selected.png), [dark](15/dark/07-filter-selected.png) |
| Settings > Filters | [light](26/light/08-settings-filters.png), [dark](26/dark/08-settings-filters.png) | [light](15/light/08-settings-filters.png), [dark](15/dark/08-settings-filters.png) |
| Settings > Presets | [light](26/light/09-settings-presets.png), [dark](26/dark/09-settings-presets.png) | [light](15/light/09-settings-presets.png), [dark](15/dark/09-settings-presets.png) |
| A preset from another computer: General | [light](26/light/10-preset-general.png), [dark](26/dark/10-preset-general.png) | [light](15/light/10-preset-general.png), [dark](15/dark/10-preset-general.png) |
| Format | [light](26/light/11-preset-format.png), [dark](26/dark/11-preset-format.png) | [light](15/light/11-preset-format.png), [dark](15/dark/11-preset-format.png) |
| Files | [light](26/light/12-preset-files.png), [dark](26/dark/12-preset-files.png) | [light](15/light/12-preset-files.png), [dark](15/dark/12-preset-files.png) |
| Afterward, before its program is allowed | [light](26/light/13-preset-programs-to-allow.png), [dark](26/dark/13-preset-programs-to-allow.png) | [light](15/light/13-preset-programs-to-allow.png), [dark](15/dark/13-preset-programs-to-allow.png) |
| Afterward, with the program allowed and selected | [light](26/light/14-preset-afterward.png), [dark](26/dark/14-preset-afterward.png) | [light](15/light/14-preset-afterward.png), [dark](15/dark/14-preset-afterward.png) |
| File > Extract with Preset | [light](26/light/15-extract-with-preset.png), [dark](26/dark/15-extract-with-preset.png) | [light](15/light/15-extract-with-preset.png), [dark](15/dark/15-extract-with-preset.png) |
| The extraction with the choices and the note of the preset | [light](26/light/16-extraction-form.png), [dark](26/dark/16-extraction-form.png) | [light](15/light/16-extraction-form.png), [dark](15/dark/16-extraction-form.png) |
| One file was skipped, so the archive was not moved | [light](26/light/17-archive-stays.png), [dark](26/dark/17-archive-stays.png) | [light](15/light/17-archive-stays.png), [dark](15/dark/17-archive-stays.png) |
| File > New Archive with Preset | [light](26/light/18-new-archive-with-preset.png), [dark](26/dark/18-new-archive-with-preset.png) | [light](15/light/18-new-archive-with-preset.png), [dark](15/dark/18-new-archive-with-preset.png) |
| A new archive with the preset, before items are added | [light](26/light/19-choose-items.png), [dark](26/dark/19-choose-items.png) | [light](15/light/19-choose-items.png), [dark](15/dark/19-choose-items.png) |
| The review names the filter, the folder and what follows | [light](26/light/20-creation-review.png), [dark](26/dark/20-creation-review.png) | [light](15/light/20-creation-review.png), [dark](15/dark/20-creation-review.png) |
| The program failed. Try Again does only what was not done | [light](26/light/21-action-failed.png), [dark](26/dark/21-action-failed.png) | [light](15/light/21-action-failed.png), [dark](15/dark/21-action-failed.png) |
| The archive after Try Again | [light](26/light/22-actions-done.png), [dark](26/dark/22-actions-done.png) | [light](15/light/22-actions-done.png), [dark](15/dark/22-actions-done.png) |
| Activity: the actions that were done | [light](26/light/23-activity-afterward.png), [dark](26/dark/23-activity-afterward.png) | [light](15/light/23-activity-afterward.png), [dark](15/dark/23-activity-afterward.png) |
| Activity: the actions that failed before | [light](26/light/24-activity-afterward-failed.png), [dark](26/dark/24-activity-afterward-failed.png) | [light](15/light/24-activity-afterward-failed.png), [dark](15/dark/24-activity-afterward-failed.png) |

`report.json` of [macOS 26](26/report.json) and [macOS 15](15/report.json) has
the keys of each step, the element with the focus after it
(`AXFocusedUIElement`), the texts of each question and the items of each menu.

- The script types "harbr", goes one letter back, types "o", then "x", and
  deletes it. After each step the list has 0, 8, 0 and 8 files, the field has
  the text and the keyboard, and the next letter goes in at the caret (#788). No
  Tab or Return is pressed.
- In each state of the filter window Delete, its last button, is in view without
  scrolling, also with a note of three lines.
- A preset with a program from another computer opens with "ArcForge does not
  run them until you allow them". Only Allow These Programs lets it run.
- `Plan.txt` was there before the extraction and was skipped, so `Field
  notes.zip` stays where it is and there is no Try Again. The program that
  failed keeps `Summary.txt` in its folder. After Try Again the server has one
  copy of the archive, and `Summary.txt` is in Done.
- No control of these windows is without an accessible name.

VoiceOver, Increase Contrast, an input method in the Value field, Intel and
macOS 11 to 14 were not checked for this topic. A test of the AppKit window
covers the unfinished text of an input method.
