# Keyboard-only archive workflow on macOS

This replay is part of #41. It drives ArcForge with Quartz keyboard events
only, posted to the HID event tap. It sends no pointer events and calls no
accessibility actions. It starts from an empty window, opens an archive
through the AppKit Open panel, browses, searches, renames an entry, opens
Settings and the unsaved-changes alert, saves a copy, extracts it and closes
the archive. After each step the replay reads the state through the macOS
accessibility API, captures the window and checks files with Python's
`zipfile`. The [accessibility tree audit](../macos-accessibility-tree/README.md)
comes from the same run.

## Source and run

The [hosted run](https://github.com/stokaro/arcforge/actions/runs/48589565770)
built and replayed probe commit
[`9500e8a0`](https://github.com/stokaro/arcforge/commit/9500e8a05d0028fc3c076fa73dd729fb642404c8).
That commit merges p1/accessibility `ed1f4332` (the product) with the replay
scripts at `e3d6b8b1`. The package job ran
`cargo xtask package --target aarch64-apple-darwin` with Rust 1.100.1 on
`macos-26`. [BUILD-INFO.json](macos-26-arm64/BUILD-INFO.json) records
`source_commit` `9500e8a0` with `source_dirty` false, and
[versions.txt](macos-26-arm64/versions.txt) records tree `8250860` for
`crates/` and `740ebf5` for `apps/`. Both replay jobs used that one package.

The scripts are
[check_macos_keyboard_workflow.swift](https://github.com/stokaro/arcforge/blob/9500e8a05d0028fc3c076fa73dd729fb642404c8/scripts/check_macos_keyboard_workflow.swift),
[check_macos_accessibility_tree.swift](https://github.com/stokaro/arcforge/blob/9500e8a05d0028fc3c076fa73dd729fb642404c8/scripts/check_macos_accessibility_tree.swift)
and the display helper
[capture_macos_window.swift](https://github.com/stokaro/arcforge/blob/9500e8a05d0028fc3c076fa73dd729fb642404c8/scripts/capture_macos_window.swift).
The artifacts are
[macos-keyboard-accessibility-macos-26](https://github.com/stokaro/arcforge/actions/runs/48589565770/artifacts/16424874027)
and
[macos-keyboard-accessibility-macos-15](https://github.com/stokaro/arcforge/actions/runs/48589565770/artifacts/16425374929).
They expire on 2026-12-24. The files here are the original artifact files,
copied without changes.

| | [macOS 26](macos-26-arm64/) | [macOS 15](macos-15-arm64/) |
| --- | --- | --- |
| Runner image | `macos-26` 20261130.0538.1 | `macos-15` 20261207.0585.1 |
| macOS | 26.7.2 (25G332) | 15.8.3 (24H241) |
| Architecture | arm64 | arm64 |
| Display | 1600 × 1200 points at 1× ([display.json](macos-26-arm64/display.json)) | 1600 × 1200 points at 1× ([display.json](macos-15-arm64/display.json)) |
| Archive window | 1280 × 800 points, 1280 × 800 pixels | 1280 × 800 points, 1280 × 800 pixels |
| Settings window | 540 × 258 pixels | 540 × 254 pixels |
| Appearance | Light | Light |
| Result | All 11 steps passed | All 11 steps passed |

## Fixture

The replay writes `Archive fixtures/Desktop smoke.zip` with Python's
`zipfile`. It holds two stored entries dated 2026-01-15 10:30:00:
`Guide.txt` (36 bytes, "ArcForge native desktop smoke test.") and
`Notes.txt` (26 bytes, "Rename this staged entry."). ArcForge starts with
`ARCFORGE_PORTABLE_HOME` set to a fresh folder. Its `settings.json` sets the
light appearance and asks for a 1180 × 760 window. The display helper
switches the display to 1600 × 1200 before launch, and the replay measured
the archive window at 1280 × 800 points.

## Captures

Each PNG is `screencapture -R` of the window's frame. It includes the AppKit
title bar, toolbar and any attached sheet. It does not include the menu bar,
the window shadow or the rest of the desktop, apart from what shows through
the rounded corners.

| Scene | Keys | Checked state | macOS 26 | macOS 15 |
| --- | --- | --- | --- | --- |
| Empty start | none | Title "Untitled" | [01](macos-26-arm64/01-empty-start.png) | [01](macos-15-arm64/01-empty-start.png) |
| Open panel | Command-O | AppKit Open panel as a sheet, with Cancel and Open | [02](macos-26-arm64/02-open-panel.png) | [02](macos-15-arm64/02-open-panel.png) |
| Archive open | Command-Shift-G, Command-V (path), Return, Return | Sheet closed, title "Desktop smoke.zip", both rows listed | [03](macos-26-arm64/03-opened.png) | [03](macos-15-arm64/03-opened.png) |
| Browse | Down, Down, Up | Guide.txt, then Notes.txt, then Guide.txt selected. Focus is the selected row | [04](macos-26-arm64/04-browse.png) | [04](macos-15-arm64/04-browse.png) |
| Search | Command-F, "notes" | Focus in the toolbar search field, only Notes.txt listed | [05](macos-26-arm64/05-search.png) | [05](macos-15-arm64/05-search.png) |
| Name editor | Escape, keys back to the rows (below), Down, Return | Text field "New name" with value "Notes.txt" | [06](macos-26-arm64/06-rename-field.png) | [06](macos-15-arm64/06-rename-field.png) |
| Staged rename | Command-Right, Command-Shift-Left, "Notes renamed.txt", Return | Row "Notes renamed.txt, Renamed from Notes.txt" selected and focused, title "Desktop smoke.zip – Edited" | [07](macos-26-arm64/07-rename-staged.png) | [07](macos-15-arm64/07-rename-staged.png) |
| Settings | Command-Comma, then Command-W | "ArcForge Settings" opens, and Command-W closes only Settings | [08](macos-26-arm64/08-settings.png) | [08](macos-15-arm64/08-settings.png) |
| Unsaved changes | Command-W, then Escape | AppKit alert sheet with Save, Don't Save and Cancel. Escape keeps the archive open | [09](macos-26-arm64/09-unsaved-changes-alert.png) | [09](macos-15-arm64/09-unsaved-changes-alert.png) |
| Save As panel | Command-Shift-S | Save sheet with "Save As:" set to "Desktop smoke edited" | [10](macos-26-arm64/10-save-as-panel.png) | [10](macos-15-arm64/10-save-as-panel.png) |
| Saved copy | Command-Right, Command-Shift-Left, "Desktop smoke edited.zip", Return | Title "Desktop smoke edited.zip". `zipfile` reads Guide.txt and Notes renamed.txt with the expected SHA-256, and the source is byte-identical | [11](macos-26-arm64/11-saved-copy.png) | [11](macos-15-arm64/11-saved-copy.png) |
| Folder panel | Command-R | AppKit folder panel with New Folder, Cancel and Open | [12](macos-26-arm64/12-extract-folder-panel.png) | [12](macos-15-arm64/12-extract-folder-panel.png) |
| Extraction options | Command-Shift-G, Command-V (folder), Return, Return | AppKit "Extract Archive" sheet. Focus in Folder name, value "Desktop smoke edited-extracted" | [13](macos-26-arm64/13-extraction-options.png) | [13](macos-15-arm64/13-extraction-options.png) |
| Extraction review | Return (Continue…) | Alert sheet with Extract, Review Metadata… and Cancel | [14](macos-26-arm64/14-extraction-review.png) | [14](macos-15-arm64/14-extraction-review.png) |
| Extraction report | Return (Extract) | "Extraction complete" with Done and Copy Destination. Both files on disk match the saved entries | [15](macos-26-arm64/15-extraction-report.png) | [15](macos-15-arm64/15-extraction-report.png) |
| Closed | Return (Done), Command-W | Title "Untitled", empty workspace | [16](macos-26-arm64/16-closed.png) | [16](macos-15-arm64/16-closed.png) |

[replay.json](macos-26-arm64/replay.json) ([macOS 15](macos-15-arm64/replay.json))
records each step's keys, duration, window title, focused element, rows and
sheets.

## Observations

- The archive rows are `AXRow` elements with subrole `AXOutlineRow` in an
  `AXOutline` named "Archive contents". The selected row has `AXSelected`
  true and no `AXValue`, and it is the focused element after each arrow key.
- After Escape clears Search, the way back to the rows differs. On macOS 15
  focus moves to the window, Down does nothing, and one Tab focuses the
  selected row. On macOS 26 focus stays in the search field. Tab moves to
  Search Files in the Files pane, a second Tab leaves it there, and
  Command-Option-Right (Focus Next Pane) reaches the rows. The replay tries
  these keys in order and records each attempt.
- After the Open, Save and Extract panels close, the application reports no
  focused element until the next key press.
- The Inspector's checksum pop-up is on its Information page. The AppKit
  control that selects that page is missing from the accessibility tree and
  has no menu command (#705), so this keyboard-only replay does not reach the
  checksum pop-up.

## Limits

These are window captures from hosted virtual machines at 1× scale in the
light appearance. They do not cover Retina displays, the dark appearance,
Keyboard navigation (Full Keyboard Access) turned on, or Intel Macs. The
replay checks the accessibility tree and the files. It does not show what a
screen reader says; see the VoiceOver section of the
[accessibility tree audit](../macos-accessibility-tree/README.md).
