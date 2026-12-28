# J · Settings and reusable choices

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [I · Explorer, display and accessibility](I.md) · [K · Help and desktop setup](K.md)

Design renders · 21 states. Select an ID in the text to follow a transition. The numbers identify states, including alternative outcomes.

- [J01. General and appearance](#j01-general-and-appearance)
- [J02. Command strip customization](#j02-command-strip-customization)
- [J03. Column order and visibility](#j03-column-order-and-visibility)
- [J04. Extraction defaults](#j04-extraction-defaults)
- [J05. Creating and saving ZIP archives](#j05-creating-and-saving-zip-archives)
- [J06. File handling and preferred applications](#j06-file-handling-and-preferred-applications)
- [J07. Formats, capabilities and Windows defaults](#j07-formats-capabilities-and-windows-defaults)
- [J08. Pinned places and unavailable drives](#j08-pinned-places-and-unavailable-drives)
- [J09. Manage saved filters](#j09-manage-saved-filters)
- [J10. Creation and extraction presets](#j10-creation-and-extraction-presets)
- [J11. Remembered passwords](#j11-remembered-passwords)
- [J12. Concurrency and activity retention](#j12-concurrency-and-activity-retention)
- [J13. Settings search by synonym](#j13-settings-search-by-synonym)
- [J14. Select by filter and inspect matches](#j14-select-by-filter-and-inspect-matches)
- [J15. Creation preset and output pattern](#j15-creation-preset-and-output-pattern)
- [J16. Import review and duplicate names](#j16-import-review-and-duplicate-names)
- [J17. Forget every saved password](#j17-forget-every-saved-password)
- [J18. Reset preferences and layout](#j18-reset-preferences-and-layout)
- [J19. Extraction preset and inherited options](#j19-extraction-preset-and-inherited-options)
- [J20. Local approval for an imported program](#j20-local-approval-for-an-imported-program)
- [J21. Unreadable preferences and recovery](#j21-unreadable-preferences-and-recovery)

## J01. General and appearance

Press Ctrl+, in an archive window or choose Settings from More.

![ArcForge Windows · J01 · General and appearance](J01.png)

Apply and save changes immediately. Keep Settings modal to the owning window. Back returns to the same entry, pane and draft. A temporary layout change must never replace a saved pane width.

## J02. Command strip customization

Open Toolbar or choose Customize toolbar from View in [B03](B.md#b03-view-and-layout).

![ArcForge Windows · J02 · Command strip customization](J02.png)

Drag or use Move up and Move down to reorder. A removed action remains in More and Find a command. Hiding the strip preserves this order and an accessible path back.

## J03. Column order and visibility

Choose Columns in Settings. The header menu in [B08](B.md#b08-header-menu) provides the same visibility choices.

![ArcForge Windows · J03 · Column order and visibility](J03.png)

Keep Name visible and first. Toggle a field to show or hide it. Reordering works with a grip or the keyboard. Turning off automatic sizing preserves manual widths.

## J04. Extraction defaults

Choose Extracting in Settings.

![ArcForge Windows · J04 · Extraction defaults](J04.png)

Keep the short form by default. Change a default for future extractions without resetting the current plan. Preserve the download mark unless the user explicitly opts out.

## J05. Creating and saving ZIP archives

Open Creating and saving. The example uses the Standard profile.

![ArcForge Windows · J05 · Creating and saving ZIP archives](J05.png)

Choose a profile for subsequent ZIP writes. No limits remains the factory default. Preserve all explicit choices across upgrades and retain free-space protection on every profile.

## J06. File handling and preferred applications

Choose Opening files with Field notes.zip open.

![ArcForge Windows · J06 · File handling and preferred applications](J06.png)

Review changes to the archive filename encoding before applying them. Open With preferences affect ArcForge. The system association remains under Formats. An excluded document can still be opened explicitly as an archive.

## J07. Formats, capabilities and Windows defaults

Open Formats and select ZIP.

![ArcForge Windows · J07 · Formats, capabilities and Windows defaults](J07.png)

Filter by operation, extension or handler. Enter opens the selected format details. Open Default apps hands the choice to Windows. Keep the search, sort and selected format when the user returns.

## J08. Pinned places and unavailable drives

Open Places or choose Edit places from the Files pane.

![ArcForge Windows · J08 · Pinned places and unavailable drives](J08.png)

Browse with the system folder picker. Moving a pin updates Files and the destination menus. A disconnected drive keeps its entry. Locate points it to a new folder. Removing a pin leaves the folder on disk.

## J09. Manage saved filters

Choose Filters, then select PNG illustrations.

![ArcForge Windows · J09 · Manage saved filters](J09.png)

Edit and preview opens [J14](J.md#j14-select-by-filter-and-inspect-matches). Duplicate creates a separate filter. Copy as JSON uses the CLI format. Reconcile changes from other windows when focus returns. Preserve newer rules with an explanation when they cannot run.

## J10. Creation and extraction presets

Choose Presets in Settings and set Inbox as the extraction default.

![ArcForge Windows · J10 · Creation and extraction presets](J10.png)

Edit opens [J15](J.md#j15-creation-preset-and-output-pattern) and Import opens [J16](J.md#j16-import-review-and-duplicate-names) after file selection. Defaults apply to the next matching command. No preset bypasses a default once. Warn before exporting paths or program arguments. Keep passwords and local approvals out of exports.

## J11. Remembered passwords

Choose Passwords on a system with a credential store.

![ArcForge Windows · J11 · Remembered passwords](J11.png)

Forget all opens [J17](J.md#j17-forget-every-saved-password). Show the archive-specific command only when applicable. When the store is unavailable, explain why and allow a one-time password without saving it.

## J12. Concurrency and activity retention

Choose Advanced.

![ArcForge Windows · J12 · Concurrency and activity retention](J12.png)

Choose Automatic or 1–4. Raising the limit can start queued work. Lowering it allows running jobs to finish. Retain nothing, 100 or 1,000 operations. Confirm Clear log before removing saved history and damaged copies. Reset settings opens [J18](J.md#j18-reset-preferences-and-layout).

## J13. Settings search by synonym

Enter “quarantine” in Find a setting from any page.

![ArcForge Windows · J13 · Settings search by synonym](J13.png)

Match names, descriptions and aliases. Reveal the matching page and scroll to the outlined control without changing its value. Enter moves focus to the control. Escape clears the query first and restores the previous page.

## J14. Select by filter and inspect matches

Choose Edit rules in [B18](B.md#b18-select-by-filter), then select PNG illustrations. Edit and preview in [J09](J.md#j09-manage-saved-filters) opens the saved filter directly.

![ArcForge Windows · J14 · Select by filter and inspect matches](J14.png)

Recompute 250 ms after input and on archive changes. Disable actions until results are valid and current. Select clears search and reveals matches. Extract uses these exact entries over any preset filter. Delete stages one undoable change. Cancel retains the draft until quit.

## J15. Creation preset and output pattern

Edit Release in [J10](J.md#j10-creation-and-extraction-presets) and enter Release-{name} in General.

![ArcForge Windows · J15 · Creation preset and output pattern](J15.png)

Preview the filename immediately. Block invalid patterns inline. Keep unspecified choices inherited. An explicit choice for this run overrides the preset, then settings, then built-in defaults. Save returns to Release. Cancel discards the edits.

## J16. Import review and duplicate names

Choose Import in [J10](J.md#j10-creation-and-extraction-presets) and open Studio presets.json.

![ArcForge Windows · J16 · Import review and duplicate names](J16.png)

Validate the whole transfer file before replacing settings. Reject files above 1 MiB or more than 100 total presets. On failure identify the preset and field. Import adds both entries with unique names. Cancel leaves all presets unchanged.

## J17. Forget every saved password

Choose Forget all in [J11](J.md#j11-remembered-passwords).

![ArcForge Windows · J17 · Forget every saved password](J17.png)

Give Cancel initial focus. Escape returns without removing anything. Confirm removes ArcForge credentials, including those for moved archives. Keep open documents usable until close. Report any store error in [J11](J.md#j11-remembered-passwords).

## J18. Reset preferences and layout

Choose Reset settings in [J12](J.md#j12-concurrency-and-activity-retention).

![ArcForge Windows · J18 · Reset preferences and layout](J18.png)

Keep focus on Cancel. Confirm restores the defaults and opens General. Escape returns to Advanced without changes. If saving fails, preserve the current configuration and offer the settings file location.

## J19. Extraction preset and inherited options

Edit Review copies from [J10](J.md#j10-creation-and-extraction-presets).

![ArcForge Windows · J19 · Extraction preset and inherited options](J19.png)

Configure placement, conflicts, metadata, password, filter and follow-up actions independently. Leave unspecified choices inherited. Save updates the preset for future runs. The current extraction plan keeps its own edits. Cancel returns to the selected preset.

## J20. Local approval for an imported program

After [J16](J.md#j16-import-review-and-duplicate-names), edit Print handoff and open Afterward.

![ArcForge Windows · J20 · Local approval for an imported program](J20.png)

Run nothing during import, editing or approval. Require local approval before use or let the user remove the action. Any change to the executable, arguments or timeout revokes approval. Skip an unapproved default and explain why in the operation window.

## J21. Unreadable preferences and recovery

Open Settings after ArcForge could not read settings.json.

![ArcForge Windows · J21 · Unreadable preferences and recovery](J21.png)

Keep the original file intact. Use defaults for unreadable values and suspend log persistence. Reveal the file in Explorer or retry after repair. If retry succeeds, repopulate the same page. Back resumes the archive session.

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [I · Explorer, display and accessibility](I.md) · [K · Help and desktop setup](K.md) · [Icon credits](NOTICES.md)
