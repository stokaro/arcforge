# One operation across three desktops

[Gallery](README.md) · [Acceptance plan](Acceptance.md) · [Source menu table](../../commands.md) · [Mapping data](parity.json) · [Checker](verify.py)

The baseline is `1106d2c4791f419b27187d34ae30fa0b817fdcfe`. Every one of the 124 Linux rows, 123 Windows rows and 149 macOS rows in the source inventory has a review route. Linux contains two contextual settings entries. The Mac inventory contains shell controls and distribution-specific commands. The 29 extra Mac rows below require separate interpretation. **These are mappings for review, not passing test results.** A reference image can show the invocation, the effect or the nearest relevant failure state.

The tuples in the JSON record the menu, title and shortcut literally. A blank shortcut means none was listed. A dash in this table means no separate static row was paired. Inspect dynamic menus and dispatch as well. A Linux Help search can replace a system menu search for discoverability. A Linux FUSE folder and a Mac read-only image can serve the same purpose with different consent and lifetime rules.

## Linux routes

| Linux command | Windows route | macOS route | State | Acceptance condition |
| --- | --- | --- | --- | --- |
| File › New Archive… `Ctrl+N` | File › New archive… `Ctrl+N` | File › New Archive… `Command-N` | [F01](F.md#f01) | Start a creation draft. Keep the current archive and its edits intact. |
| File › New Window `Ctrl+Alt+N` | File › New window `Ctrl+Alt+N` | File › New Window `Option-Command-N` | [A01](A.md#a01) | Open an independent empty window with its own navigation and document state. |
| File › New Archive with Preset › Edit Presets… | File › New archive with preset › Edit presets… | File › New Archive with Preset › Edit Presets… | [J15](J.md#j15) | Edit creation presets and inspect the resulting name without writing an archive. |
| File › Open Archive… `Ctrl+O` | File › Open archive… `Ctrl+O` | File › Open… `Command-O` | [A05](A.md#a05) | Choose files through the system picker. A cancelled request preserves the current document. |
| File › Open by Path… | File › Open by path… | File › Open by Path… | [A18](A.md#a18) | Resolve the entered local path. Keep the previous archive if opening fails. |
| File › Open As… | File › Open as… | File › Open As… | [A12](A.md#a12) | Choose a supported interpretation explicitly before replacing the current listing. |
| File › Open as Folder | File › Open as folder | File › Open as Folder in Finder | [I01](I.md#i01) | Mount an eligible saved source read-only. Explain the Flatpak restriction and omit the command in Snap. |
| File › Close Archive `Ctrl+W` | File › Close archive `Ctrl+W` | File › Close Archive `Command-W` | [G06](G.md#g06) | Resolve workers and edits before closing this archive. Cancel preserves the draft. |
| File › Save `Ctrl+S` | File › Save `Ctrl+S` | File › Save `Command-S` | [G07](G.md#g07) | Recheck the source, verify the rewrite and publish only to the reviewed target. Keep edits on failure. |
| File › Save As… `Ctrl+Shift+S` | File › Save as… `Ctrl+Shift+S` | File › Save As… `Shift-Command-S` | [G15](G.md#g15) | Review a separate destination. Preserve the source and reject a changed replacement target. |
| File › Revert to Saved | File › Revert to saved | File › Revert to Saved | [G16](G.md#g16) | Confirm discarding pending changes before reloading the saved archive. |
| File › Rename Archive… | File › Rename archive… | File › Rename… | [H17](H.md#h17) | Rename the archive file itself and refresh its path only after success. |
| File › Move Archive To › Move to Trash | File › Move archive to › Move to Recycle Bin | — | [H18](H.md#h18) | Request desktop Trash. If unavailable, keep the original and report the failure. |
| File › Move Archive To › Other Folder… | File › Move archive to › Other folder… | File › Move To… | [H16](H.md#h16) | Move the archive to a chosen folder. Preserve the original until the destination is verified. |
| File › Move Archive To › Edit Places… | File › Move archive to › Edit places… | — | [J08](J.md#j08) | Change saved location labels and order without moving any files. |
| File › Direct Mode | File › Direct mode | File › Direct Mode | [G08](G.md#g08) | Resolve pending edits and confirm automatic saves before enabling on an eligible document. |
| File › Collect Copied Files | File › Collect copied files | File › Collect Copied Files | [A04](A.md#a04) | Collect new file lists in the empty window only while collection is enabled. |
| File › New Archive from Collection… | File › New archive from collection… | File › New Archive from Collection… | [A04](A.md#a04) | Start creation with the collected paths. Cancelling returns to the intact collection. |
| File › Clear Collection | File › Clear collection | File › Clear Collection | [A04](A.md#a04) | Clear collected references only. The original files stay on disk. |
| File › Cancel Operation | File › Cancel operation | File › Cancel Operation `Command-Period` | [A06](A.md#a06) | Request a stop once for the owning operation. Wait for its actual terminal result. |
| File › Quit `Ctrl+Q` | File › Exit | ArcForge › Quit ArcForge `Command-Q` | [N07](N.md#n07) | Resolve active work, external copies and edits per owner. Cancel interrupts the quit sequence. |
| Edit › Undo `Ctrl+Z` | Edit › Undo `Ctrl+Z` | Edit › Undo `Command-Z` | [G05](G.md#g05) | Undo in the focused text editor or restore the previous staged document state. |
| Edit › Redo `Ctrl+Shift+Z` | Edit › Redo `Ctrl+Y` | Edit › Redo `Shift-Command-Z` | [G05](G.md#g05) | Redo an undone edit while that history branch remains valid. |
| Edit › Cut `Ctrl+X` | Edit › Cut `Ctrl+X` | Edit › Cut `Command-X` | [G24](G.md#g24) | Defer source removal until the destination commits the exact transferred entries. |
| Edit › Copy `Ctrl+C` | Edit › Copy `Ctrl+C` | Edit › Copy `Command-C` | [G29](G.md#g29) | Keep selected identities available between archive windows. Explain unavailable external clipboard transfers. |
| Edit › Paste `Ctrl+V` | Edit › Paste `Ctrl+V` | Edit › Paste `Command-V` | [G18](G.md#g18) | Review incoming files or copied members at the current destination before staging. |
| Edit › Rename… `F2` | Edit › Rename… `F2` | Edit › Rename… | [G03](G.md#g03) | Edit the selected member name inline. Reject collisions and preserve the original on Escape. |
| Edit › Delete `Delete` | Edit › Delete `Delete` | Edit › Delete Selected | [G19](G.md#g19) | Stage removal of eligible selected entries and descendants as one undoable change. |
| Edit › Select All `Ctrl+A` | Edit › Select all `Ctrl+A` | Edit › Select All `Command-A` | [B17](B.md#b17) | Select the visible scope of the focused control without extending a filtered selection. |
| Edit › Select None | Edit › Select none | Edit › Deselect All `Option-Command-A` | [B01](B.md#b01) | Clear the archive selection. Restore the archive summary and disable selection-only commands. |
| Edit › Select by Filter… | Edit › Select by filter… | Edit › Select by Filter… | [J14](J.md#j14) | Preview matching records before selecting, extracting or staging deletion. |
| Edit › Search Archive `Ctrl+F` | Edit › Search archive `Ctrl+F` | Edit › Find… `Command-F` | [B10](B.md#b10) | Focus the archive query. Preserve ancestor context and leave unmatched results empty. |
| Edit › Search in Files `Ctrl+Shift+F` | Edit › Search in Files `Ctrl+Shift+F` | Edit › Search in Files `Option-Command-F` | [B12](B.md#b12) | Filter the Files pane independently of the archive query. |
| Edit (except Plasma) › Preferences… `Ctrl+,` | File › Settings… `Ctrl+,` | ArcForge › Settings… `Command-Comma` | [J01](J.md#j01) | On desktops other than Plasma, open modeless preferences and apply supported changes immediately. |
| View › Outline `Ctrl+2` | View › Outline `Ctrl+2` | View › as Outline `Command-2` | [B02](B.md#b02) | Show the hierarchy, retain expansion and restore the surviving selection by identity. |
| View › Full Paths `Ctrl+1` | View › Full paths `Ctrl+1` | View › as List `Command-1` | [B04](B.md#b04) | Show full paths and preserve the final component when space is limited. |
| View › Flat List `Ctrl+5` | View › Flat list `Ctrl+5` | View › as Flat List `Command-5` | [B07](B.md#b07) | Show basenames with their folders. Distinguish duplicate names by record identity. |
| View › Columns `Ctrl+3` | View › Columns `Ctrl+3` | View › as Columns `Command-3` | [B05](B.md#b05) | Preserve parent context and the selected folder across adjacent columns. |
| View › Icons `Ctrl+4` | View › Icons `Ctrl+4` | View › as Icons `Command-4` | [B06](B.md#b06) | Display bounded thumbnails or file icons without changing the selected records. |
| View › Preview Selected | View › Preview selected | View › Preview Selected | [B02](B.md#b02) | Reveal the Inspector File tab and request the selected member within preview limits. |
| View › Open Preview Window `Space` | View › Open preview window `Space` | File › Quick Look `Command-Y` | [C10](C.md#c10) | Open a separate built-in preview. Dismiss back to the original row or control. |
| View › Browse Images in Full Screen | View › Browse images in full screen | View › Browse Images in Full Screen | [C11](C.md#c11) | Navigate visible images in order. Leave full screen before dismissing the viewer. |
| View › Large List Icons | View › Large list icons | View › Large List Icons | [B26](B.md#b26) | Resize rows and icons together while preserving the current row and scroll anchor. |
| View › Folders First | View › Folders first | View › Folders First | [B03](B.md#b03) | Group sibling folders first in either direction. Keep their children attached. |
| View › Sort By › Archive Order | View › Sort by › Archive order | View › Sort By › Archive Order | [B19](B.md#b19) | Restore provider order without changing entry identities. |
| View › Sort By › Name | View › Sort by › Name | View › Sort By › Name | [B19](B.md#b19) | Order by name within the active view and retain the same selected records. |
| View › Sort By › Modified | View › Sort by › Modified | View › Sort By › Modified | [B19](B.md#b19) | Order by modification time. Keep unknown dates distinct from real timestamps. |
| View › Sort By › Size | View › Sort by › Size | View › Sort By › Size | [B19](B.md#b19) | Order by uncompressed size without reading member payloads. |
| View › Sort By › Kind | View › Sort by › Kind | View › Sort By › Kind | [B19](B.md#b19) | Order by the displayed kind and retain the selected record across ties. |
| View › Sort By › Ratio | View › Sort by › Ratio | View › Sort By › Ratio | [B19](B.md#b19) | Order by compression ratio. Preserve unavailable values for unknown sizes. |
| View › Sort By › Ascending | View › Sort by › Ascending | View › Sort By › Ascending | [B19](B.md#b19) | Apply increasing order to the current key without changing folder grouping. |
| View › Sort By › Descending | View › Sort by › Descending | View › Sort By › Descending | [B19](B.md#b19) | Apply decreasing order to the current key without changing folder grouping. |
| View › Visible Columns › Auto Size Columns | View › Visible columns › Auto size columns | View › Columns › Auto Size Columns | [B08](B.md#b08) | Fit columns to visible content while retaining manual widths for manual mode. |
| View › Visible Columns › Name | View › Visible columns › Name | View › Columns › Name | [B08](B.md#b08) | Keep Name first and visible when changing column order or visibility. |
| View › Visible Columns › Modified | View › Visible columns › Modified | View › Columns › Modified | [B08](B.md#b08) | Toggle the modification time without changing the current order. |
| View › Visible Columns › Size | View › Visible columns › Size | View › Columns › Size | [B08](B.md#b08) | Toggle uncompressed size and preserve unknown values. |
| View › Visible Columns › Kind | View › Visible columns › Kind | View › Columns › Kind | [B08](B.md#b08) | Toggle the file or folder kind without changing the view. |
| View › Visible Columns › Packed | View › Visible columns › Packed | View › Columns › Packed | [B08](B.md#b08) | Toggle packed size. Leave uncomputed staged values unavailable. |
| View › Visible Columns › Ratio | View › Visible columns › Ratio | View › Columns › Ratio | [B08](B.md#b08) | Toggle compression ratio where both required sizes are known. |
| View › Visible Columns › Attributes | View › Visible columns › Attributes | View › Columns › Attributes | [B08](B.md#b08) | Toggle recorded attributes without changing permissions on disk. |
| View › Visible Columns › Path | View › Visible columns › Path | View › Columns › Path | [B08](B.md#b08) | Toggle the path while retaining access to the full unabridged value. |
| View › Visible Columns › CRC-32 | View › Visible columns › CRC-32 | View › Columns › CRC-32 | [B08](B.md#b08) | Toggle the recorded CRC-32 without starting a checksum job. |
| View › Visible Columns › Comment | View › Visible columns › Comment | View › Columns › Comment | [B08](B.md#b08) | Toggle the recorded comment without opening an editor. |
| View › Visible Columns › Index | View › Visible columns › Index | View › Columns › Index | [B08](B.md#b08) | Toggle the archive record index independently of display order. |
| View › Visible Columns › Status | View › Visible columns › Status | View › Columns › Status | [B08](B.md#b08) | Toggle the status text and retain accessible change markers. |
| View › Visible Columns › Total Size | View › Visible columns › Total size | View › Columns › Total Size | [B08](B.md#b08) | Toggle total size and keep incomplete totals distinguishable. |
| View › Visible Columns › Method | View › Visible columns › Method | View › Columns › Method | [B08](B.md#b08) | Toggle the recorded compression method where available. |
| View › Only Staged Changes | View › Only staged changes | View › Only Staged Changes | [G04](G.md#g04) | Limit the view to staged changes and their ancestors without modifying save scope. |
| View › Files Pane `Ctrl+B` | View › Files pane `Ctrl+B` | View › Show Sidebar `Command-B` | [M02](M.md#m02) | Hide or restore Files at its preferred width. Keep the archive selection. |
| View › Info and Preview | View › Info and preview | View › Show Inspector `Command-I` | [B20](B.md#b20) | Toggle the Inspector independently and retain its chosen tab. |
| View › Inspector Tab › File | View › Inspector tab › File | View › Inspector › Overview | [B02](B.md#b02) | Reveal the File tab with the eligible preview or the applicable selection summary. |
| View › Inspector Tab › Info | View › Inspector tab › Info | View › Inspector › Information | [C01](C.md#c01) | Reveal recorded properties and explicit integrity actions for the current selection. |
| View › Inspector Tab › Hex | View › Inspector tab › Hex | View › Inspector › Hex | [C04](C.md#c04) | Show original bytes and offsets. Mark unchecked ranges accurately. |
| View › Hidden Items `Ctrl+H` | View › Hidden items | View › Show Hidden Files `Shift-Command-Period` | [N05](N.md#n05) | Toggle hidden filesystem items in Files without changing the archive filter. |
| View › Refresh Files Pane `F5` | View › Refresh Files pane `F5` | View › Refresh Sidebar | [B13](B.md#b13) | Refresh filesystem locations. Clear stale results when access is lost. |
| View › Appearance › Follow System Style | View › Appearance › Use system setting | View › Appearance › System | [L16](L.md#l16) | Follow the desktop appearance portal when available and keep explicit choices usable. |
| View › Appearance › Light | View › Appearance › Light | View › Appearance › Light | [J01](J.md#j01) | Apply Light in place. Preserve focus, selection and pending work. |
| View › Appearance › Dark | View › Appearance › Dark | View › Appearance › Dark | [J01](J.md#j01) | Apply Dark in place. Preserve focus, selection and pending work. |
| View › Customize Toolbar… | View › Customize toolbar… | View › Customize Toolbar… | [J02](J.md#j02) | Change visible commands, order and labels. Keep equivalent menu access. |
| View › Focus Previous Pane `Shift+F6` | View › Focus previous pane `Shift+F6` | View › Focus Previous Pane `Option-Command-Left Arrow` | [M09](M.md#m09) | Move focus to the previous visible pane without changing selection. |
| View › Focus Next Pane `F6` | View › Focus next pane `F6` | View › Focus Next Pane `Option-Command-Right Arrow` | [M09](M.md#m09) | Move focus to the next visible pane without changing selection. |
| View › Hide Toolbar | View › Hide toolbar | View › Hide Toolbar `Option-Command-T` | [N03](N.md#n03) | Toggle the toolbar and preserve its order for restoration. |
| View › Activity `Ctrl+J` | View › Activity `Ctrl+J` | Window › Activity `Option-Command-0` | [E03](E.md#e03) | Show running, waiting and completed work. Resume decisions on the original job. |
| Go › Back `Alt+Left` | Go › Back `Alt+Left` | Go › Back `Command-[` | [B24](B.md#b24) | Restore the previous location and its surviving selection and scroll anchor. |
| Go › Forward `Alt+Right` | Go › Forward `Alt+Right` | Go › Forward `Command-]` | [B24](B.md#b24) | Revisit the next location while forward history remains valid. |
| Go › Open `Enter` | Go › Open `Enter` | Go › Open `Command-Down Arrow` | [C17](C.md#c17) | Enter a folder, open an eligible nested archive or hand a verified copy to the chosen app. |
| Go › Enclosing Folder `Alt+Up` | Go › Enclosing folder `Alt+Up` | Go › Enclosing Folder `Command-Up Arrow` | [B24](B.md#b24) | Return to the parent and reveal the previous folder or nested archive member. |
| Archive › Extract All… | Archive › Extract all… | Archive › Extract All… `Command-R` | [D01](D.md#d01) | Plan the entire eligible archive explicitly and review the destination. |
| Archive › Extract Selected… | Archive › Extract selected… | Archive › Extract Selected… `Shift-Command-R` | [D01](D.md#d01) | Plan the selected identities only. Never broaden an empty selection to the whole archive. |
| Archive › Extract with Preset › Edit Presets… | Archive › Extract with preset › Edit presets… | Archive › Extract with Preset › Edit Presets… | [J19](J.md#j19) | Edit extraction defaults and inherited choices without running the preset. |
| Archive › New Folder `Ctrl+Shift+N` | Archive › New folder `Ctrl+Shift+N` | Archive › New Folder `Shift-Command-N` | [G20](G.md#g20) | Stage a named folder at the selected or current location in an editable archive. |
| Archive › Add Files… `Ctrl+D` | Archive › Add files… `Ctrl+D` | Archive › Add Files… `Command-D` | [G01](G.md#g01) | Review files from the system chooser before staging one reversible change. |
| Archive › Add Folder… | Archive › Add folder… | Archive › Add Folder… | [G01](G.md#g01) | Review the chosen directory and its hierarchy before adding it. |
| Archive › Update from Disk › Update Files… | Archive › Update from disk › Update files… | Archive › Update from Disk › Update Files… | [H20](H.md#h20) | Add new files and refresh older copies after reviewing the comparison. |
| Archive › Update from Disk › Update Folder… | Archive › Update from disk › Update folder… | Archive › Update from Disk › Update Folder… | [H20](H.md#h20) | Include the directory name when adding new files and refreshing older copies. |
| Archive › Update from Disk › Freshen Files… | Archive › Update from disk › Freshen files… | Archive › Update from Disk › Freshen Files… | [H20](H.md#h20) | Refresh older existing members only. Skip new input files. |
| Archive › Update from Disk › Freshen Folder… | Archive › Update from disk › Freshen folder… | Archive › Update from Disk › Freshen Folder… | [H20](H.md#h20) | Keep the directory name and refresh only existing members within that scope. |
| Archive › Update from Disk › Synchronize Folder… | Archive › Update from disk › Synchronize folder… | Archive › Update from Disk › Synchronize Folder… | [G02](G.md#g02) | Review additions, updates and proposed removals separately before staging. |
| Archive › Test Archive `Ctrl+T` | Archive › Test archive `Ctrl+T` | Archive › Test Archive `Command-T` | [H01](H.md#h01) | Test the entire saved archive, including hidden entries. Report actual coverage on cancellation. |
| Archive › Repair Archive… | Archive › Repair archive… | Archive › Repair Archive… | [H03](H.md#h03) | Repair a new copy only when recovery data permits and verify the result. |
| Archive › Rebuild Volumes… | Archive › Rebuild volumes… | Archive › Rebuild Volumes… | [H04](H.md#h04) | Validate recovery coverage and every reconstructed part before publishing the set. |
| Archive › Convert Archive… | Archive › Convert archive… | Archive › Convert Archive… | [H05](H.md#h05) | Review format losses and verify separate output before publication. |
| Archive › Portable Cleanup… | Archive › Portable cleanup… | Archive › Portable Cleanup… | [H06](H.md#h06) | Stage approved removals of verified metadata only. Preserve ambiguous and unpaired files. |
| Archive › Export Listing › Full Archive › CSV… | Archive › Export listing › Full archive › CSV… | Archive › Export Listing › Full Archive › CSV… | [H14](H.md#h14) | Export the full listing as CSV in archive order, respecting staged names and deletions. |
| Archive › Export Listing › Full Archive › Text… | Archive › Export listing › Full archive › Text… | Archive › Export Listing › Full Archive › Text… | [H14](H.md#h14) | Export the full listing as text in archive order, respecting staged names and deletions. |
| Archive › Export Listing › Current View › CSV… | Archive › Export listing › Current view › CSV… | Archive › Export Listing › Current View › CSV… | [H14](H.md#h14) | Export the current view as CSV in its visible display order. |
| Archive › Export Listing › Current View › Text… | Archive › Export listing › Current view › Text… | Archive › Export Listing › Current View › Text… | [H14](H.md#h14) | Export the current view as text in its visible display order. |
| Archive › Export Listing › Selection › CSV… | Archive › Export listing › Selection › CSV… | Archive › Export Listing › Selection › CSV… | [H14](H.md#h14) | Export the selection as CSV with each selected descendant included once. |
| Archive › Export Listing › Selection › Text… | Archive › Export listing › Selection › Text… | Archive › Export Listing › Selection › Text… | [H14](H.md#h14) | Export the selection as text with each selected descendant included once. |
| Archive › Export as EML… | Archive › Export as EML… | Archive › Export as EML… | [H15](H.md#h15) | Export eligible messages to EML and identify missing attachments per message. |
| Archive › Set Password… | Archive › Set password… | Archive › Set Password… | [H11](H.md#h11) | Review setting, changing or removing protection. Keep this separate from keyring storage. |
| Archive › Filename Encoding… | Archive › Filename encoding… | Archive › Filename Encoding… `Shift-Command-E` | [H07](H.md#h07) | Preview and apply a name interpretation without rewriting the archive. |
| Archive › Convert Filenames to UTF-8… | Archive › Convert filenames to UTF-8… | Archive › Convert Filenames to UTF-8… | [H08](H.md#h08) | Review collisions before staging conversion of names and comments to UTF-8. |
| Archive › ZIP Write Limits… | Archive › ZIP write limits… | Archive › ZIP Write Limits… | [H09](H.md#h09) | Review the ZIP write profile. Preserve the free-space reserve and existing drafts. |
| Archive › macOS Metadata in Archives… | Archive › macOS metadata in archives… | Archive › macOS Metadata in Archives… | [H10](H.md#h10) | Skip verified AppleDouble pairs by default, keep them as files or ask each time. |
| Settings (Plasma) › Configure ArcForge… `Ctrl+,` | — | ArcForge › Settings… `Command-Comma` | [J26](J.md#j26) | On Plasma, open the same modeless preferences through the Settings menu. |
| Help › Help `F1` | Help › View help `F1` | Help › ArcForge Help `Command-Question Mark` | [K01](K.md#k01) | Open the guide corresponding to the installed build. |
| Help › Release Notes | Help › Release notes | Help › Release Notes | [K01](K.md#k01) | Prefer bundled release notes and fall back to the corresponding online document. |
| Help › License and Notices | Help › License and notices | Help › License and Notices | [K01](K.md#k01) | Open bundled notices when present or the corresponding online document. |
| Help › Report an Issue… | Help › Report an issue… | Help › Report an Issue… | [K09](K.md#k09) | Disclose shared build details before opening an editable issue form. Never submit automatically. |
| Help › Copy Diagnostics | Help › Copy diagnostics | Help › Copy Diagnostics | [K02](K.md#k02) | Copy sanitized diagnostics locally and confirm only after the clipboard accepts them. |
| Help › Desktop Setup… | Help › Desktop setup… | Help › Desktop Setup… | [K03](K.md#k03) | Check available integrations and explain missing services without changing desktop settings. |
| Help › Show Settings File | Help › Open settings file location | Help › Show Settings File in Finder | [K08](K.md#k08) | Reveal the active settings file or open its directory if item selection is unavailable. |
| Help › Find a Command… `Ctrl+Shift+P` | Help › Find a command… `Ctrl+Shift+P` | — | [B15](B.md#b15) | Search by command, menu or synonym. Explain disabled actions and recheck availability on invocation. |

## Remaining Mac inventory

| macOS row | Classification | Linux state | Review or exception |
| --- | --- | --- | --- |
| ArcForge › About ArcForge | Package | [K04](K.md#k04) | Expose version, architecture and build in About or support details. |
| ArcForge › ArcForge Pro and Ultimate… | Distribution | [K03](K.md#k03) | No StoreKit screen on Linux. Determine availability from the Linux package and provider. |
| ArcForge › Install Command-Line Tool… | Package | [K03](K.md#k03) | Install afc through the chosen package where supplied. No in-app privilege prompt. |
| ArcForge › Remove Command-Line Tool… | Package | [K03](K.md#k03) | Let the package manager remove its own files. Preserve user data. |
| ArcForge › Install Spotlight Importer… | Host | [I16](I.md#i16) | Keep the registered desktop handlers. No Spotlight importer belongs on Linux. |
| ArcForge › Remove Spotlight Importer… | Host | [K03](K.md#k03) | Remove only the package-owned integration, preserving user associations. |
| ArcForge › Hide ArcForge `Command-H` | Window manager | [M13](M.md#m13) | Use the shell window switcher or minimize. Preserve each document. |
| ArcForge › Hide Others `Option-Command-H` | Window manager | [M13](M.md#m13) | Defer visibility of unrelated programs to the window manager. |
| ArcForge › Show All | Window manager | [M13](M.md#m13) | Let the shell restore windows. Do not steal focus. |
| File › Open Recent › Clear Recent Archives | Dynamic | [A20](A.md#a20) | Verify per-item removal and clearing all eligible recent paths separately. |
| File › Archive Folders › No Open Folders | Dynamic | [I04](I.md#i04) | Use Mounted Archives with a true empty state. Distinguish an unavailable helper. |
| View › Sort By › Packed | Dynamic | [B19](B.md#b19) | Make the column visible. Verify keyboard Sort By, header sorting and the current sort after hiding the column. Never read payloads just to sort. |
| View › Sort By › Attributes | Dynamic | [B19](B.md#b19) | Make the column visible. Verify keyboard Sort By, header sorting and the current sort after hiding the column. Never read payloads just to sort. |
| View › Sort By › Path | Dynamic | [B19](B.md#b19) | Make the column visible. Verify keyboard Sort By, header sorting and the current sort after hiding the column. Never read payloads just to sort. |
| View › Sort By › CRC-32 | Dynamic | [B19](B.md#b19) | Make the column visible. Verify keyboard Sort By, header sorting and the current sort after hiding the column. Never read payloads just to sort. |
| View › Sort By › Comment | Dynamic | [B19](B.md#b19) | Make the column visible. Verify keyboard Sort By, header sorting and the current sort after hiding the column. Never read payloads just to sort. |
| View › Sort By › Index | Dynamic | [B19](B.md#b19) | Make the column visible. Verify keyboard Sort By, header sorting and the current sort after hiding the column. Never read payloads just to sort. |
| View › Sort By › Status | Dynamic | [B19](B.md#b19) | Make the column visible. Verify keyboard Sort By, header sorting and the current sort after hiding the column. Never read payloads just to sort. |
| View › Sort By › Total Size | Dynamic | [B19](B.md#b19) | Make the column visible. Verify keyboard Sort By, header sorting and the current sort after hiding the column. Never read payloads just to sort. |
| View › Sort By › Method | Dynamic | [B19](B.md#b19) | Make the column visible. Verify keyboard Sort By, header sorting and the current sort after hiding the column. Never read payloads just to sort. |
| View › Toolbar Icons Only | Review | [J02](J.md#j02) | Check that compact icons remain labelled for assistive tools. No literal Mac display-style promise. |
| View › Toolbar Icons and Text | Review | [J02](J.md#j02) | Review discoverability of labelled commands and overflow across widths. |
| View › Toolbar Text Only | Review | [J02](J.md#j02) | Track text-only toolbar mode as a presentation difference. Preserve command access. |
| View › Enter Full Screen `Control-Command-F` | Review | [M12](M.md#m12) | Window maximize and full-screen image browsing are distinct. Verify document full screen or record the unresolved difference. |
| Archive › Forget Remembered Password | Conditional | [H21](H.md#h21) | Forget one stored credential through the available Secret Service route. Verify actual menu and ownership. |
| Archive › Forget All Remembered Passwords… | Conditional | [J17](J.md#j17) | Confirm removal of all ArcForge credentials, then surface failures. |
| Window › Minimize `Command-M` | Window manager | [M13](M.md#m13) | Minimize through the window manager. Preserve the document. |
| Window › Zoom | Window manager | [M12](M.md#m12) | Maximize and restore, retaining the user’s pane widths. |
| Window › Bring All to Front | Window manager | [N02](N.md#n02) | Use shell task switching. Do not force global activation. |

## Checks beyond the inventory

- Generate runtime menus with all optional columns visible, then hide the active sort column. The [shared column code](../../../crates/ui-egui/src/columns.rs) includes each shown key and the active sort. A shorter default Linux menu cannot establish a missing sort operation.
- Enumerate recent archives, mounted folders, settings destinations, presets, external handlers and credential removal with dependencies present and absent. Verify command dispatch and disabled reasons through Find a Command, screen reader and keyboard.
- Compare archive results across the three platforms. Record per-package, per-format and filesystem restrictions independently. A visible menu item cannot establish that a workflow is available.
- Run `python3 verify.py` from this folder in the design checkout. Pass `--inventory /path/to/another/checkout/docs/commands.md` to detect changes against another revision. Regenerate the menu inventory in that checkout using the project's normal workflow first.
