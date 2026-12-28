# B · Browse, search and select

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [A · Open and recover an archive](A.md) · [C · Inspect and preview files](C.md)

Design renders · 24 states. Select an ID in the text to follow a transition. The numbers identify states, including alternative outcomes.

- [B01. Archive without a selection](#b01-archive-without-a-selection)
- [B02. Outline and keyboard focus](#b02-outline-and-keyboard-focus)
- [B03. View and layout](#b03-view-and-layout)
- [B04. Full paths](#b04-full-paths)
- [B05. Columns](#b05-columns)
- [B06. Icons and real thumbnails](#b06-icons-and-real-thumbnails)
- [B07. Flat list with folder context](#b07-flat-list-with-folder-context)
- [B08. Header menu](#b08-header-menu)
- [B09. Collapse a selected descendant](#b09-collapse-a-selected-descendant)
- [B10. Archive search](#b10-archive-search)
- [B11. Zero matches](#b11-zero-matches)
- [B12. Browse the filesystem](#b12-browse-the-filesystem)
- [B13. Independent search in Files](#b13-independent-search-in-files)
- [B14. Manage a pin](#b14-manage-a-pin)
- [B15. Overflow and keyboard menus](#b15-overflow-and-keyboard-menus)
- [B16. Find a command](#b16-find-a-command)
- [B17. Multi-selection context menu](#b17-multi-selection-context-menu)
- [B18. Select by filter](#b18-select-by-filter)
- [B19. Sort and restore archive order](#b19-sort-and-restore-archive-order)
- [B20. Additional sort keys](#b20-additional-sort-keys)
- [B21. Disambiguate recent archives](#b21-disambiguate-recent-archives)
- [B22. Toolbar with text labels only](#b22-toolbar-with-text-labels-only)
- [B23. Toolbar with icons only](#b23-toolbar-with-icons-only)
- [B24. Folder history and breadcrumbs](#b24-folder-history-and-breadcrumbs)

## B01. Archive without a selection

[A06](A.md#a06-opening-an-archive) completes or Select none clears the list.

![ArcForge Windows · B01 · Archive without a selection](B01.png)

The Inspector shows archive totals. Extract all plans the full archive. A single click on a member leads to [B02](B.md#b02-outline-and-keyboard-focus).

## B02. Outline and keyboard focus

Choose Outline with Ctrl+2 and select Alpine lake.png.

![ArcForge Windows · B02 · Outline and keyboard focus](B02.png)

Focus, selection and the expanded folder are independent. Space opens [C10](C.md#c10-detached-preview). Ctrl-click adds or removes a member.

## B03. View and layout

Open View by pointer or keyboard.

![ArcForge Windows · B03 · View and layout](B03.png)

Choose a layout to reach [B02](B.md#b02-outline-and-keyboard-focus) or [B04](B.md#b04-full-paths)–[B07](B.md#b07-flat-list-with-folder-context). Keep the active member if visible. Escape restores the View button.

## B04. Full paths

Press Ctrl+1.

![ArcForge Windows · B04 · Full paths](B04.png)

Resolve duplicate basenames using their complete paths. Sorting and selection operate on member IDs. Ctrl+2 returns to Outline.

## B05. Columns

Press Ctrl+3 and open Illustrations.

![ArcForge Windows · B05 · Columns](B05.png)

The left column tracks the parent. Right enters the child column. Alt+Up returns to the parent, Alt+Left and Alt+Right follow history.

## B06. Icons and real thumbnails

Press Ctrl+4 inside Illustrations.

![ArcForge Windows · B06 · Icons and real thumbnails](B06.png)

Arrows move by tile. Shift extends the range. Space previews the current image. Folder history survives the change of view.

## B07. Flat list with folder context

Press Ctrl+5.

![ArcForge Windows · B07 · Flat list with folder context](B07.png)

Show the basename once per record with a separate Folder column. Reveal in folder returns to the correct parent and focuses that record.

## B08. Header menu

Focus a header and press `Shift+F10`.

![ArcForge Windows · B08 · Header menu](B08.png)

Name stays first. Toggle a column or auto-size, then return to the same header. Column widths and order survive reopening.

## B09. Collapse a selected descendant

Collapse Illustrations with the disclosure arrow.

![ArcForge Windows · B09 · Collapse a selected descendant](B09.png)

Remove the hidden member from the selection. Focus the parent without selecting it. Reopening the branch must not silently restore a selection.

## B10. Archive search

From [B01](B.md#b01-archive-without-a-selection) press Ctrl+F and enter .png.

![ArcForge Windows · B10 · Archive search](B10.png)

Keep ancestors for context. Nothing is selected. Extract resolves the four matching leaves. A manual selection takes precedence. Clear restores the prior outline.

## B11. Zero matches

Change the archive query to summit.

![ArcForge Windows · B11 · Zero matches](B11.png)

The primary results action is disabled. Never silently fall back to all files. Clear search restores focus and the previous scroll position.

## B12. Browse the filesystem

Show Files with Ctrl+B and expand the Projects pin.

![ArcForge Windows · B12 · Browse the filesystem](B12.png)

Arrow keys traverse the tree. F5 refreshes this pane only. Opening a real archive follows [A06](A.md#a06-opening-an-archive). A selected archive entry can be dropped on a pin as in [D02](D.md#d02-drag-to-a-pinned-folder).

## B13. Independent search in Files

Press Ctrl+Shift+F and type maps.

![ArcForge Windows · B13 · Independent search in Files](B13.png)

Only the filesystem list is filtered. Ctrl+F restores the archive query. Clearing Files returns to its last expanded path.

## B14. Manage a pin

Open the Projects context menu.

![ArcForge Windows · B14 · Manage a pin](B14.png)

Renaming changes only the display label. Unpin removes the shortcut. Move up and Move down provide the keyboard alternative to dragging.

## B15. Overflow and keyboard menus

Activate … or enter the menu hierarchy with Alt or `F10`.

![ArcForge Windows · B15 · Overflow and keyboard menus](B15.png)

Down and Up navigate, Right enters a group, Left returns. Escape restores focus. A custom toolbar never removes the corresponding command from this hierarchy.

## B16. Find a command

Press Ctrl+Shift+P and type extract.

![ArcForge Windows · B16 · Find a command](B16.png)

Enter invokes the highlighted available action. Disabled options remain explained. Escape returns to the invoking pane without changing the archive query.

## B17. Multi-selection context menu

Shift-click through First light.png, then press `Shift+F10` or right-click inside the range.

![ArcForge Windows · B17 · Multi-selection context menu](B17.png)

Retain all three files. Right-clicking outside the range retargets the menu. Escape restores the lead row without changing the anchor.

## B18. Select by filter

Choose Edit › Select by filter.

![ArcForge Windows · B18 · Select by filter](B18.png)

Preview matching members before changing the selection. Select 4 files selects the four matching records. Edit rules opens [J14](J.md#j14-select-by-filter-and-inspect-matches). Cancel restores the original anchor and focus.

## B19. Sort and restore archive order

Choose View › Sort by.

![ArcForge Windows · B19 · Sort and restore archive order](B19.png)

Changing direction preserves the highlighted entry and scroll anchor. Archive order restores the order stored in the container. More sort keys opens [B20](B.md#b20-additional-sort-keys).

## B20. Additional sort keys

Open More sort keys from [B19](B.md#b19-sort-and-restore-archive-order).

![ArcForge Windows · B20 · Additional sort keys](B20.png)

Match the macOS inventory even if a field is hidden. Choose CRC-32 to change sort order without computing hashes. The chosen key is checked on return. Escape closes one level at a time.

## B21. Disambiguate recent archives

Open recent archives from File. Two successful opens share a basename.

![ArcForge Windows · B21 · Disambiguate recent archives](B21.png)

Show the paths and retain at most 12 eligible opens. Choose a row to open it. Its menu removes only that entry. Clear removes the eligible history without deleting files. A missing source opens [A14](A.md#a14-unavailable-recent-file).

## B22. Toolbar with text labels only

In [J02](J.md#j02-command-strip-customization) choose Text only and return to the archive.

![ArcForge Windows · B22 · Toolbar with text labels only](B22.png)

Keep Files, Inspector and the split action identifiable without relying on glyphs. More retains the command hierarchy. Changing presentation never clears the user’s order.

## B23. Toolbar with icons only

Choose Icons only, then focus Add files with the keyboard.

![ArcForge Windows · B23 · Toolbar with icons only](B23.png)

Expose its name and Ctrl+D in the tooltip and UI Automation. Both halves of Extract need names and distinct actions. Use [J02](J.md#j02-command-strip-customization) to restore icons with labels or hide the strip.

## B24. Folder history and breadcrumbs

Navigate into Illustrations and return from a sibling folder. Open the history menu on Back.

![ArcForge Windows · B24 · Folder history and breadcrumbs](B24.png)

Choose a real folder to restore its view, scroll and lead member if still present. Alt+Left and Alt+Right follow visits. Alt+Up or the parent breadcrumb goes up one level. Escape dismisses history.

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [A · Open and recover an archive](A.md) · [C · Inspect and preview files](C.md) · [Icon credits](NOTICES.md)
