# Keyboard-only archive workflow on macOS

This replay is part of #41. It drives ArcForge with Quartz keyboard events
only, posted to the HID event tap, and sends no pointer events. It opens an
archive through the AppKit Open panel, browses, searches, renames an entry,
opens Settings and the unsaved-changes alert, saves a copy, extracts it, sorts
the list from the menu bar and closes the archive. Then it starts ArcForge
again with Keyboard navigation (Full Keyboard Access) on and goes through each
native window with Tab. After each step it reads the state through the macOS
accessibility API, captures the window and checks files with Python's
`zipfile`. One command, File > Open by Path…, is chosen with `AXPress`.

The [accessibility tree and placement checks](../macos-accessibility-tree/README.md)
ran on the same package. That page also has the VoiceOver checks and names the
package of each.

## Source and run

The product is commit `51262012`. The package comes from
[run 48755930903](https://github.com/stokaro/arcforge/actions/runs/48755930903),
which built probe commit `3999e21f` with
`cargo xtask package --target aarch64-apple-darwin` and Rust 1.100.1 on
`macos-26`. The probe commit adds check scripts and workflows to the product:
`crates/`, `apps/`, `vendor/`, `xtask/`, `Cargo.toml` and `Cargo.lock` are
identical to `51262012`. BUILD-INFO.json
([macOS 26](macos-26-arm64/BUILD-INFO.json), [macOS 15](macos-15-arm64/BUILD-INFO.json))
records the commit with `source_dirty` false. versions.txt
([macOS 26](macos-26-arm64/versions.txt), [macOS 15](macos-15-arm64/versions.txt))
records the system, the runner image and the trees of `crates/` and `apps/`.

The files here come from the
[replay run](https://github.com/stokaro/arcforge/actions/runs/48760114207) of
probe commit `0e7a23c8` on that package. They are the original artifact files,
copied without changes. The artifacts expire on 2026-12-25. The scripts are
[check_macos_keyboard_workflow.swift](../../scripts/check_macos_keyboard_workflow.swift),
[check_macos_accessibility_tree.swift](../../scripts/check_macos_accessibility_tree.swift)
and the display helper
[capture_macos_window.swift](../../scripts/capture_macos_window.swift).

| | [macOS 26](macos-26-arm64/) | [macOS 15](macos-15-arm64/) |
| --- | --- | --- |
| Runner image | `macos-26` 20261130.0538.1 | `macos-15` 20261130.0572.1 |
| macOS | 26.7.2 (25G332), arm64 | 15.8.2 (24H232), arm64 |
| Display | [1600 × 1200 points at 1×](macos-26-arm64/display.json) | [1600 × 1200 points at 1×](macos-15-arm64/display.json) |
| Archive window | 1280 × 800 points, 1280 × 800 pixels | 1280 × 800 points, 1280 × 800 pixels |
| Settings window | 540 × 258 pixels | 540 × 254 pixels |
| Appearance | Light | Light |
| Result | All 31 steps passed | All 31 steps passed |

## Fixture

The replay writes `Archive fixtures/Desktop smoke.zip` with Python's
`zipfile`. It holds two stored entries dated 2026-01-15 10:30:00:
`Guide.txt` (36 bytes, "ArcForge native desktop smoke test.") and
`Notes.txt` (26 bytes, "Rename this staged entry."). For the conflict sheet
it writes `Conflict.zip` with `Docs/Guide.txt` and a stored `Docs/Large.bin`
of 4 GiB, and puts another `Docs/Guide.txt` into the destination. ArcForge
starts with `ARCFORGE_PORTABLE_HOME` set to a fresh folder. Its
`settings.json` sets the light appearance and asks for a 1180 × 760 window.

## Captures

Most frames are `screencapture -R` of the window's frame, with the AppKit
title bar, toolbar and any attached sheet. Frames 19, 20 and 28 show the whole
display.

| Scene | Keys | Checked state | macOS 26 | macOS 15 |
| --- | --- | --- | --- | --- |
| Empty start | none | Title "Untitled" | [01](macos-26-arm64/01-empty-start.png) | [01](macos-15-arm64/01-empty-start.png) |
| Open panel | Command-O | AppKit Open panel as a sheet, with Cancel and Open | [02](macos-26-arm64/02-open-panel.png) | [02](macos-15-arm64/02-open-panel.png) |
| Archive open | Command-Shift-G, Command-V (path), Return, Return | Both rows listed. Focus is the outline "Archive contents", nothing selected | [03](macos-26-arm64/03-opened.png) | [03](macos-15-arm64/03-opened.png) |
| Browse | Down, Down, Up | Guide.txt, Notes.txt, Guide.txt selected. Focus is the selected row | [04](macos-26-arm64/04-browse.png) | [04](macos-15-arm64/04-browse.png) |
| Tab trail | Shift-Tab, then Tab until the loop closes | One stop for the archive name, one for the list. The first stop in the list is the selected row | [05](macos-26-arm64/05-tab-into-list.png) | [05](macos-15-arm64/05-tab-into-list.png) |
| Files tree | Tab to Files, Home, End, arrow keys, Return | Arrow keys move the focus without reading a folder. Right and Return open and close Downloads | [06](macos-26-arm64/06-files-tree.png) | [06](macos-15-arm64/06-files-tree.png) |
| Inspector page | Control-F2, then View > Inspector > Information | The page control shows Information, and "Checksum algorithm" has the value CRC32 | [07](macos-26-arm64/07-inspector-information.png) | [07](macos-15-arm64/07-inspector-information.png) |
| Search | Command-F, "notes" | Focus in the toolbar search field, only Notes.txt listed. Escape returns the focus to the list | [08](macos-26-arm64/08-search.png) | [08](macos-15-arm64/08-search.png) |
| Name editor | Return on Notes.txt | Text field "New name" with the value Notes.txt | [09](macos-26-arm64/09-rename-field.png) | [09](macos-15-arm64/09-rename-field.png) |
| Staged rename | "Notes renamed.txt", Return | Row "Notes renamed.txt, Renamed from Notes.txt" selected and focused | [10](macos-26-arm64/10-rename-staged.png) | [10](macos-15-arm64/10-rename-staged.png) |
| Settings | Command-Comma | Pop-up button "Archive filename fallback" | [11](macos-26-arm64/11-settings.png) | [11](macos-15-arm64/11-settings.png) |
| Unsaved changes | Command-W, then Escape | Alert with Save, Don't Save and Cancel. Escape keeps the archive open | [12](macos-26-arm64/12-unsaved-changes-alert.png) | [12](macos-15-arm64/12-unsaved-changes-alert.png) |
| Save As panel | Command-Shift-S | "Save As:" has the value "Desktop smoke edited" | [13](macos-26-arm64/13-save-as-panel.png) | [13](macos-15-arm64/13-save-as-panel.png) |
| Saved copy | "Desktop smoke edited.zip", Return | Both entries have the expected SHA-256, and the source archive is byte-identical | [14](macos-26-arm64/14-saved-copy.png) | [14](macos-15-arm64/14-saved-copy.png) |
| Folder panel | Command-R | AppKit folder panel with New Folder, Cancel and Open | [15](macos-26-arm64/15-extract-folder-panel.png) | [15](macos-15-arm64/15-extract-folder-panel.png) |
| Extraction options | Command-Shift-G, Command-V (folder), Return, Return | Focus in Folder name | [16](macos-26-arm64/16-extraction-options.png) | [16](macos-15-arm64/16-extraction-options.png) |
| Extraction review | Return | Alert with Extract, Review Metadata… and Cancel | [17](macos-26-arm64/17-extraction-review.png) | [17](macos-15-arm64/17-extraction-review.png) |
| Extraction report | Return | Both files on disk match the saved entries | [18](macos-26-arm64/18-extraction-report.png) | [18](macos-15-arm64/18-extraction-report.png) |
| Sort menu | Control-F2, then View > Sort By | Archive Order is checked, Size is highlighted | [19](macos-26-arm64/19-sort-by-menu.png) | [19](macos-15-arm64/19-sort-by-menu.png) |
| Sorted | Return on Size, then the same menu | Size and Ascending are checked, and the rows changed their order | [20](macos-26-arm64/20-sorted-by-size.png) | [20](macos-15-arm64/20-sorted-by-size.png) |
| Closed | Command-W | Title "Untitled" | [21](macos-26-arm64/21-closed.png) | [21](macos-15-arm64/21-closed.png) |
| Command Availability | Space on Command Availability… | Alert with the text area "Details" and the button Done | [28](macos-26-arm64/28-command-availability.png) | [28](macos-15-arm64/28-command-availability.png) |
| Filename review | Command-Shift-E | Pop-up buttons Scope and Encoding, the table "Paths" and the text area "Selected path" | [22](macos-26-arm64/22-filename-review.png) | [22](macos-15-arm64/22-filename-review.png) |
| Open by Path | `AXPress` on File > Open by Path…, "x" | Text field "Archive path" | [24](macos-26-arm64/24-open-by-path.png) | [24](macos-15-arm64/24-open-by-path.png) |
| New Archive panel | Command-N, Space on Review Contents…, Return | Pop-up buttons Where and Format | [23](macos-26-arm64/23-new-archive-save-panel.png) | [23](macos-15-arm64/23-new-archive-save-panel.png) |
| Archive password | Space on Options…, Password… and Encrypt Files… | Two password fields and three options | [25](macos-26-arm64/25-new-archive-password.png) | [25](macos-15-arm64/25-new-archive-password.png) |
| Extraction conflicts | Command-R into a folder that has Docs/Guide.txt | Table "Existing items", pop-up button "Action for selection" | [26](macos-26-arm64/26-extraction-conflicts.png) | [26](macos-15-arm64/26-extraction-conflicts.png) |
| Extraction progress | Space on Keep both, Return | Cancel Extraction has the focus, and Space on it stops the extraction | [27](macos-26-arm64/27-extraction-progress.png) | [27](macos-15-arm64/27-extraction-progress.png) |

[replay.json](macos-26-arm64/replay.json) ([macOS 15](macos-15-arm64/replay.json))
records each step's keys, duration, window title, focused element, rows and
sheets.

## Faults found and fixed

Earlier runs of this replay and of the accessibility checks found five faults.
They are fixed in `51262012`:

- #758: Tab did not reach every control in Settings and in the filename
  review.
- #761: the archive list did not take the keyboard from an AppKit control,
  such as Search Files, when the VoiceOver cursor went to it.
- #762: no element had the focus after Load Full Preview, because its button
  goes away.
- #767: VO-Backslash opened a folder and closed it again at once.
- #769: on macOS 15 the list in the Command Availability alert lay partly under
  its scroll bar, so a long line lost the end of its last letter.

## Observations

- The archive rows are `AXRow` elements with subrole `AXOutlineRow` in an
  `AXOutline` named "Archive contents". The focus is on the outline after the
  Open panel closes, and on the selected row after each arrow key.
- Escape in the toolbar search returns the focus to the list. If the search
  has hidden the selected row, nothing is selected and the next Down selects
  a row. Tab, Shift-Tab and Escape leave both search fields.
- In the Files tree the arrow keys move the focus only. `fs_usage` saw no
  folder read before Right or Return opened Downloads.
- Control-Command-O, Control-Command-R and Option-Delete do nothing.
- With Keyboard navigation on, Tab visits every enabled control of each native
  window and comes round to the first one, except in the Command Availability
  alert on macOS 26:
  - Settings: Archive filename fallback, Review…, Command Availability…, Reset Workspace Settings….
  - Filename review: Encoding, Paths, Selected path, Remember for this archive, Reset, Cancel, Apply, Scope.
  - Open by Path: Archive path, Cancel, Open.
  - Extraction options: Scope, Choose…, Placement, Folder name, Leave out the archive’s folders, Leave out empty folders, Show Extraction Limits, Cancel, Continue….
  - New Archive panel: Save As:, tag editor, Where:, show more options, Format, Cancel, Save.
  - Archive password: Password, Verify, Show Password, Suggest Password, Remember this password in my keychain, Cancel. OK is disabled until
    the passwords match.
  - Extraction conflicts: Existing items, Action for selection, Back, Cancel, Note, Replace, Keep both, Skip.
    Extract is disabled until each item has a choice.
  - Extraction progress: Cancel Extraction.
- In the original Command Availability alert, Escape did not close the
  sheet because it had only a Done button. Return took two presses from
  Details and Tab stayed there on macOS 26. The current Settings window
  no longer has this alert. A [follow-up replay of the current reviews](../macos-accessibility-tree/README.md#alerts-with-a-list)
  verifies one Return and navigation in both directions on both systems (#765).
- The list in that alert ends beside its scroll bar: it is 443 points wide on
  macOS 26 and 445 on macOS 15, and the long line of `formats` wraps.
- On macOS 26 some frames have dark dashes around the first toolbar groups.
  They are in frames of ArcForge's window only and their cause is not known.

## Limits

These are captures from hosted virtual machines at 1× scale in the light
appearance. They do not cover Retina displays, the dark appearance or Intel
Macs. The focus ring and the menu bar shortcuts depend on system settings; a
runner has the defaults, apart from Keyboard navigation in the second part.
Control-F2 opened the menu bar in this replay. On some other macOS 26 runners
it did not, also not in TextEdit.
