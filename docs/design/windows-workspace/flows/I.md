# I · Explorer, display and accessibility

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [H · Maintain, convert, protect and export](H.md) · [J · Settings and reusable choices](J.md)

Design renders · 14 states. Select an ID in the text to follow a transition. The numbers identify states, including alternative outcomes.

- [I01. Open a saved archive from Explorer](#i01-open-a-saved-archive-from-explorer)
- [I02. Prepare a read-only archive folder](#i02-prepare-a-read-only-archive-folder)
- [I03. Read a file in Explorer](#i03-read-a-file-in-explorer)
- [I04. Manage open archive folders](#i04-manage-open-archive-folders)
- [I05. Release a folder and keep the others](#i05-release-a-folder-and-keep-the-others)
- [I06. Explain when the folder service is unavailable](#i06-explain-when-the-folder-service-is-unavailable)
- [I07. Preview an archive inside Explorer](#i07-preview-an-archive-inside-explorer)
- [I08. Drag an entry into an Explorer folder](#i08-drag-an-entry-into-an-explorer-folder)
- [I09. Use the Windows 10 frame](#i09-use-the-windows-10-frame)
- [I10. Give the Inspector its own view](#i10-give-the-inspector-its-own-view)
- [I11. Navigate in a contrast theme](#i11-navigate-in-a-contrast-theme)
- [I12. Enlarge text without clipping commands](#i12-enlarge-text-without-clipping-commands)
- [I13. Distinguish long paths and multilingual entries](#i13-distinguish-long-paths-and-multilingual-entries)
- [I14. Reflow across monitors and keep keyboard access](#i14-reflow-across-monitors-and-keep-keyboard-access)

## I01. Open a saved archive from Explorer

With the MSI installed, select Posters.7z and choose Show more options in Windows 11. The classic menu contains Open as folder with ArcForge.

![ArcForge Windows · I01 · Open a saved archive from Explorer](I01.png)

The command starts the same checks as File › Open as folder in ArcForge. Double-click still uses the default app. The Shell command and the preview handler in [I07](I.md#i07-preview-an-archive-inside-explorer) can be installed independently.

## I02. Prepare a read-only archive folder

Start a folder for a saved top-level ZIP, 7z or TAR. This example has thousands of items at its root.

![ArcForge Windows · I02 · Prepare a read-only archive folder](I02.png)

Stop cancels preparation. Open Explorer after the root is ready and populate subfolders on demand. Require saved changes, a current source and the default name interpretation. Offer Extract if a folder cannot be opened.

## I03. Read a file in Explorer

For the smaller Field notes.zip example, open Illustrations in the archive folder and select Alpine lake.png.

![ArcForge Windows · I03 · Read a file in Explorer](I03.png)

Opening reads and verifies the file on demand. Windows can retain local data. Close Explorer to leave the view available, or release it in [I04](I.md#i04-manage-open-archive-folders). To edit, use Extract or Open in default app from ArcForge.

## I04. Manage open archive folders

Return to ArcForge and choose File › Archive folders. Match the archive name and full source path, then select the view.

![ArcForge Windows · I04 · Manage open archive folders](I04.png)

Open folder returns to Explorer. Close folder releases only the selected view and leads to [I05](I.md#i05-release-a-folder-and-keep-the-others). Encrypted members are omitted because Windows can cache files. Done closes this list.

## I05. Release a folder and keep the others

Close Field notes.zip from [I04](I.md#i04-manage-open-archive-folders) after closing readers. Remove it from the list as soon as the view is detached.

![ArcForge Windows · I05 · Release a folder and keep the others](I05.png)

Cleanup can take longer if another app holds a file. Changes to a source also retire its view. Reopen the current archive to start again. Do not claim to erase existing copies, history or thumbnails.

## I06. Explain when the folder service is unavailable

Choose Open as folder on a computer without Windows Cloud Files. Keep the saved document and its current selection available.

![ArcForge Windows · I06 · Explain when the folder service is unavailable](I06.png)

Extract opens the normal plan for the archive. Cancel returns to the list. Portable builds also need local NTFS storage for these views. No cloud account is required.

## I07. Preview an archive inside Explorer

Enable the installed preview handler and select Field notes.zip with the Explorer preview pane open. Expand Illustrations in the outline.

![ArcForge Windows · I07 · Preview an archive inside Explorer](I07.png)

Keep the native preview read-only. Arrow keys move through rows, column headers sort and Show hidden items refreshes the count. Changing the selection cancels the previous request. No file is launched or extracted.

## I08. Drag an entry into an Explorer folder

Drag the saved Alpine lake.png entry out of the list and over the Prints folder in a separate Explorer window. Wait for the Shell copy cursor.

![ArcForge Windows · I08 · Drag an entry into an Explorer folder](I08.png)

Release for a checked copy. Escape cancels. Explorer handles its own destination conflicts. A changed source must fail the transfer. Preserve the archive selection. Dropping on an ArcForge pin follows [D02](D.md#d02-drag-to-a-pinned-folder) instead.

## I09. Use the Windows 10 frame

Open the same document without caption integration or translucent effects. Move Search archive into the client area and press Alt+Space.

![ArcForge Windows · I09 · Use the Windows 10 frame](I09.png)

Use the system window menu for move, size, minimise, maximise and close. Escape restores the previous focus. Ctrl+F still reaches search. Apply the same opaque fallback when composition is unavailable.

## I10. Give the Inspector its own view

When text size or a narrow window leaves too little room for a useful split, open the Inspector for Alpine lake.png.

![ArcForge Windows · I10 · Give the Inspector its own view](I10.png)

Back returns to the same selection, expanded folder, query, scroll offset and invoking control. Switching to Info or Hex keeps the selected entry. Restore the split when usable space returns.

## I11. Navigate in a contrast theme

Change the Windows contrast theme, then extend the selection with Shift+Down. The dotted focus outline stays on First light.png.

![ArcForge Windows · I11 · Navigate in a contrast theme](I11.png)

Expose the lead row, selection count, hierarchy level, expanded folder and both parts of Extract to UI Automation. Use current system colour pairs. Contrast and reduced motion must also apply to already-open menus and dialogs.

## I12. Enlarge text without clipping commands

Increase Windows text size while keeping the same display scale. Grow rows and headers and collapse panes to keep the selected name and sizes visible.

![ArcForge Windows · I12 · Enlarge text without clipping commands](I12.png)

Keep the focus outline on Alpine lake.png. Inspector opens [I10](I.md#i10-give-the-inspector-its-own-view). The chevron, hidden labels and overflow commands remain keyboard accessible. Text size, display scale, app zoom and density are independent.

## I13. Distinguish long paths and multilingual entries

Open the Info tab for one of two entries named Alpine lake.png. The archive is several folders deep and contains Latin, CJK and right-to-left names.

![ArcForge Windows · I13 · Distinguish long paths and multilingual entries](I13.png)

Wrap the full archive location and member path without replacing their underlying values. Copy paths uses the original selection. Keep the final component in the footer and expose the complete path to assistive technology. Preserve distinct IDs and combining marks.

## I14. Reflow across monitors and keep keyboard access

Move the focused window to a display with less logical width. Collapse Files first, keep Name and sizes readable and shrink search to a keyboard-accessible button.

![ArcForge Windows · I14 · Reflow across monitors and keep keyboard access](I14.png)

Ctrl+F restores the query. Recompute hit targets, row sizes and popup positions at each DPI change. Return to the wider monitor and restore both pane widths without losing the selection. Verify at 100%, 125%, 150% and 200% in a live build.

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [H · Maintain, convert, protect and export](H.md) · [J · Settings and reusable choices](J.md) · [Icon credits](NOTICES.md)
