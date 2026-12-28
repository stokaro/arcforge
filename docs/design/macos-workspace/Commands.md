# ArcForge for Mac · Menu review

[Design gallery](README.md) · [Command inventory](../../commands.md) · [Windows design](https://github.com/stokaro/arcforge/issues/1200)

All 149 macOS menu rows from the inventory at `1106d2c4791f`. This is a review plan. A state links to an invocation, result or nearest context in which to verify that item. Several menu rows legitimately share a frame. A dash means the inventory specifies no fixed shortcut. Dynamic recent documents, presets, service entries, toolbar-only actions and context menus add further routes.

Validate the first responder, owning document, selection, format, distribution and job phase before dispatch. A menu, a shortcut, Help search and an accessible toolbar command must agree. Check text focus separately. Escape, Return, Space and arrow keys remain contextual. Confirm changes on the actual installed application.

| Menu | Command | Shortcut | State | Expected behavior |
| --- | --- | --- | --- | --- |
| ArcForge | About ArcForge | — | [K04](K.md#k04) | Show the version, architecture and installed edition. |
| ArcForge | Settings… | `Command-Comma` | [J01](J.md#j01) | Open the existing Settings window or create it once. |
| ArcForge | ArcForge Pro and Ultimate… | — | [L03](L.md#l03) | Show verified ownership and eligible purchases in the Store app only. |
| ArcForge | Install Command-Line Tool… | — | [K06](K.md#k06) | Review the link destination in a supported direct build. |
| ArcForge | Remove Command-Line Tool… | — | [K08](K.md#k08) | Remove only the link owned by this installation. |
| ArcForge | Install Spotlight Importer… | — | [K09](K.md#k09) | Show importer location and request explicit installation. |
| ArcForge | Remove Spotlight Importer… | — | [K10](K.md#k10) | Remove the managed importer and report the remaining state. |
| ArcForge | Hide ArcForge | `Command-H` | [N01](N.md#n01) | Hide this app with its documents intact. |
| ArcForge | Hide Others | `Option-Command-H` | [N01](N.md#n01) | Hide other apps using the system command. |
| ArcForge | Show All | — | [N01](N.md#n01) | Restore hidden applications. |
| ArcForge | Quit ArcForge | `Command-Q` | [N01](N.md#n01) | Resolve changed documents, active jobs and working copies before exiting. See [N07](N.md#n07), [N08](N.md#n08) and [N09](N.md#n09). |
| File | New Archive… | `Command-N` | [F01](F.md#f01) | Start a new creation draft without replacing the current archive. |
| File | New Window | `Option-Command-N` | [A01](A.md#a01) | Open an independent document window. |
| File › New Archive with Preset | Edit Presets… | — | [J15](J.md#j15) | Edit creation presets in Settings. |
| File | Open… | `Command-O` | [A05](A.md#a05) | Choose input via the system panel. Cancel restores focus. |
| File | Open by Path… | — | [A18](A.md#a18) | Resolve a typed path without changing the current document on failure. |
| File › Open Recent | Clear Recent Archives | — | [A20](A.md#a20) | Clear only the recent list. Leave files and open windows alone. |
| File | Open As… | — | [A12](A.md#a12) | Show the available interpretations of this input. |
| File | Open as Folder in Finder | — | [I01](I.md#i01) | Open a supported saved archive as a read-only volume in the direct build. |
| File › Archive Folders | No Open Folders | — | [I04](I.md#i04) | Keep the empty menu item disabled until a volume exists. Then enumerate by source. |
| File | Quick Look | `Command-Y` | [C10](C.md#c10) | Open a separate preview for the eligible selection. See [C21](C.md#c21) for PDFs. |
| File | Close Archive | `Command-W` | [G06](G.md#g06) | Route a dirty document through Save, Discard or Cancel. |
| File | Save | `Command-S` | [G13](G.md#g13) | Commit this document only. Check its source first. A nested save can stage work in its parent. |
| File | Save As… | `Shift-Command-S` | [G15](G.md#g15) | Review a separate destination and its replacement policy. |
| File | Rename… | — | [H17](H.md#h17) | Rename the archive on disk and refresh its path. |
| File | Move To… | — | [H16](H.md#h16) | Choose a different destination for the archive file itself. |
| File | Revert to Saved | — | [G16](G.md#g16) | Confirm removal of pending edits before rereading. |
| File | Direct Mode | — | [G08](G.md#g08) | Ask before enabling writes after each supported edit. |
| File | Collect Copied Files | — | [A04](A.md#a04) | Observe new Finder file copies only while enabled. |
| File | New Archive from Collection… | — | [A04](A.md#a04) | Seed the creation draft with the collected paths. |
| File | Clear Collection | — | [A04](A.md#a04) | Forget collection rows without removing the originals. |
| File | Cancel Operation | `Command-Period` | [A06](A.md#a06) | Ask the current operation to stop. Wait for its actual outcome. |
| Edit | Undo | `Command-Z` | [G05](G.md#g05) | Undo the last change in the active responder. |
| Edit | Redo | `Shift-Command-Z` | [G05](G.md#g05) | Replay the last undone change unless history diverged. |
| Edit | Cut | `Command-X` | [G24](G.md#g24) | Defer removal until the destination commits. |
| Edit | Copy | `Command-C` | [G18](G.md#g18) | Copy the exact selection. Leave the source untouched. |
| Edit | Paste | `Command-V` | [G18](G.md#g18) | Validate the destination and resolve duplicate names before staging. |
| Edit | Rename… | — | [G03](G.md#g03) | Rename the exact member inline. |
| Edit | Delete Selected | — | [G19](G.md#g19) | Stage reversible removal of eligible rows. |
| Edit | Select All | `Command-A` | [B17](B.md#b17) | Select the applicable visible scope of the focused control. |
| Edit | Deselect All | `Option-Command-A` | [B01](B.md#b01) | Clear the selection. Show archive totals in the Inspector. |
| Edit | Select by Filter… | — | [J14](J.md#j14) | Preview matches before changing selection. |
| Edit | Find… | `Command-F` | [B10](B.md#b10) | Focus the archive query. |
| Edit | Search in Files | `Option-Command-F` | [B12](B.md#b12) | Focus the independent Files search. |
| View | as Outline | `Command-2` | [B02](B.md#b02) | Preserve tree expansion and reveal the surviving selection. |
| View | as List | `Command-1` | [B04](B.md#b04) | Show full paths in the Name column. |
| View | as Columns | `Command-3` | [B05](B.md#b05) | Restore the hierarchy and current column. |
| View | as Icons | `Command-4` | [B06](B.md#b06) | Show thumbnails with the same identities. |
| View | as Flat List | `Command-5` | [B07](B.md#b07) | Separate basename and enclosing path. |
| View | Preview Selected | — | [C10](C.md#c10) | Preview the selected member without changing it. |
| View | Browse Images in Full Screen | — | [C11](C.md#c11) | Navigate images in visible order and restore the final selection. |
| View | Folders First | — | [B03](B.md#b03) | Toggle folder grouping without changing identity. |
| View › Sort By | Archive Order | — | [B19](B.md#b19) | Restore provider ordering with a stable tie break. |
| View › Sort By | Name | — | [B19](B.md#b19) | Order by Name without changing the visible columns or reading new file content. |
| View › Sort By | Modified | — | [B19](B.md#b19) | Order by Modified without changing the visible columns or reading new file content. |
| View › Sort By | Size | — | [B19](B.md#b19) | Order by Size without changing the visible columns or reading new file content. |
| View › Sort By | Kind | — | [B19](B.md#b19) | Order by Kind without changing the visible columns or reading new file content. |
| View › Sort By | Packed | — | [B19](B.md#b19) | Order by Packed without changing the visible columns or reading new file content. |
| View › Sort By | Ratio | — | [B19](B.md#b19) | Order by Ratio without changing the visible columns or reading new file content. |
| View › Sort By | Attributes | — | [B19](B.md#b19) | Order by Attributes without changing the visible columns or reading new file content. |
| View › Sort By | Path | — | [B19](B.md#b19) | Order by Path without changing the visible columns or reading new file content. |
| View › Sort By | CRC-32 | — | [B19](B.md#b19) | Order by CRC-32 without changing the visible columns or reading new file content. |
| View › Sort By | Comment | — | [B19](B.md#b19) | Order by Comment without changing the visible columns or reading new file content. |
| View › Sort By | Index | — | [B19](B.md#b19) | Order by Index without changing the visible columns or reading new file content. |
| View › Sort By | Status | — | [B19](B.md#b19) | Order by Status without changing the visible columns or reading new file content. |
| View › Sort By | Total Size | — | [B19](B.md#b19) | Order by Total Size without changing the visible columns or reading new file content. |
| View › Sort By | Method | — | [B19](B.md#b19) | Order by Method without changing the visible columns or reading new file content. |
| View › Sort By | Ascending | — | [B19](B.md#b19) | Use increasing order for the chosen key. |
| View › Sort By | Descending | — | [B19](B.md#b19) | Use decreasing order for the chosen key. |
| View › Columns | Auto Size Columns | — | [B08](B.md#b08) | Sample visible content and fit participating columns. |
| View › Columns | Name | — | [B08](B.md#b08) | Keep Name visible and first. |
| View › Columns | Modified | — | [B08](B.md#b08) | Toggle Modified without resetting the sort or current selection. |
| View › Columns | Size | — | [B08](B.md#b08) | Toggle Size without resetting the sort or current selection. |
| View › Columns | Kind | — | [B08](B.md#b08) | Toggle Kind without resetting the sort or current selection. |
| View › Columns | Packed | — | [B08](B.md#b08) | Toggle Packed without resetting the sort or current selection. |
| View › Columns | Ratio | — | [B08](B.md#b08) | Toggle Ratio without resetting the sort or current selection. |
| View › Columns | Attributes | — | [B08](B.md#b08) | Toggle Attributes without resetting the sort or current selection. |
| View › Columns | Path | — | [B08](B.md#b08) | Toggle Path without resetting the sort or current selection. |
| View › Columns | CRC-32 | — | [B08](B.md#b08) | Toggle CRC-32 without resetting the sort or current selection. |
| View › Columns | Comment | — | [B08](B.md#b08) | Toggle Comment without resetting the sort or current selection. |
| View › Columns | Index | — | [B08](B.md#b08) | Toggle Index without resetting the sort or current selection. |
| View › Columns | Status | — | [B08](B.md#b08) | Toggle Status without resetting the sort or current selection. |
| View › Columns | Total Size | — | [B08](B.md#b08) | Toggle Total Size without resetting the sort or current selection. |
| View › Columns | Method | — | [B08](B.md#b08) | Toggle Method without resetting the sort or current selection. |
| View | Large List Icons | — | [B26](B.md#b26) | Increase row and icon dimensions together. |
| View | Only Staged Changes | — | [G04](G.md#g04) | Filter to the staged changes. Restore context on exit. |
| View | Show Sidebar | `Command-B` | [M02](M.md#m02) | Toggle Files and restore its last valid width. |
| View | Show Inspector | `Command-I` | [M03](M.md#m03) | Toggle the Inspector independently. |
| View › Inspector | Overview | — | [B02](B.md#b02) | Show the selection summary or archive totals. |
| View › Inspector | Information | — | [C01](C.md#c01) | Switch to complete recorded details and explicit hash actions. |
| View › Inspector | Hex | — | [C04](C.md#c04) | Expose bytes, offsets and integrity status. |
| View | Focus Previous Pane | `Option-Command-Left Arrow` | [M09](M.md#m09) | Move keyboard focus to the previous visible group. |
| View | Focus Next Pane | `Option-Command-Right Arrow` | [M09](M.md#m09) | Move keyboard focus to the next visible group. |
| View | Show Hidden Files | `Shift-Command-Period` | [N05](N.md#n05) | Toggle hidden entries and update command scope. |
| View | Refresh Sidebar | — | [B13](B.md#b13) | Refresh filesystem locations independently of the archive. |
| View | Toolbar Icons Only | — | [B02](B.md#b02) | Show symbols and retain accessible titles. |
| View | Toolbar Icons and Text | — | [B22](B.md#b22) | Show symbols with titles. |
| View | Toolbar Text Only | — | [B23](B.md#b23) | Use item titles only. |
| View | Hide Toolbar | `Option-Command-T` | [N03](N.md#n03) | Toggle toolbar visibility and reclaim its layout space. |
| View | Customize Toolbar… | — | [J02](J.md#j02) | Open the native customization palette. |
| View › Appearance | System | — | [N04](N.md#n04) | Follow appearance changes from macOS. |
| View › Appearance | Light | — | [N04](N.md#n04) | Force Light while retaining the current window and state. |
| View › Appearance | Dark | — | [N04](N.md#n04) | Force Dark while retaining the current window and state. |
| View | Enter Full Screen | `Control-Command-F` | [M12](M.md#m12) | Use the native document full-screen transition. |
| Go | Back | `Command-[` | [B24](B.md#b24) | Restore the previous location and scroll. |
| Go | Forward | `Command-]` | [B24](B.md#b24) | Follow forward history unless navigation branched. |
| Go | Open | `Command-Down Arrow` | [C17](C.md#c17) | Enter a folder, open an eligible child archive or confirm an external open. |
| Go | Enclosing Folder | `Command-Up Arrow` | [B24](B.md#b24) | Go up one level and reveal the previous folder. |
| Archive | Extract All… | `Command-R` | [D01](D.md#d01) | Preflight all eligible members explicitly. |
| Archive | Extract Selected… | `Shift-Command-R` | [D01](D.md#d01) | Preflight the selected identities only. Disable for empty selection. |
| Archive › Extract with Preset | Edit Presets… | — | [J19](J.md#j19) | Edit extraction presets without executing them. |
| Archive | New Folder | `Shift-Command-N` | [G20](G.md#g20) | Create an editable folder row at the current location. |
| Archive | Add Files… | `Command-D` | [G01](G.md#g01) | Pick files and review the addition. |
| Archive | Add Folder… | — | [G01](G.md#g01) | Pick a directory and review its hierarchy. |
| Archive › Update from Disk | Update Files… | — | [H20](H.md#h20) | Add new files and refresh older copies. |
| Archive › Update from Disk | Update Folder… | — | [H20](H.md#h20) | Include the directory name when updating. |
| Archive › Update from Disk | Freshen Files… | — | [H20](H.md#h20) | Replace older existing members only. |
| Archive › Update from Disk | Freshen Folder… | — | [H20](H.md#h20) | Retain the directory name and skip new members. |
| Archive › Update from Disk | Synchronize Folder… | — | [G02](G.md#g02) | Review additions, changes and removals separately. |
| Archive | Test Archive | `Command-T` | [H01](H.md#h01) | Verify the saved archive across the full scope. |
| Archive | Repair Archive… | — | [H03](H.md#h03) | Produce a separate repaired copy for eligible inputs. |
| Archive | Rebuild Volumes… | — | [H04](H.md#h04) | Review the required volumes and available recovery data. |
| Archive | Convert Archive… | — | [H05](H.md#h05) | Write to a separately reviewed format and destination. |
| Archive | Portable Cleanup… | — | [H06](H.md#h06) | Review the proposed removal list before committing. |
| Archive › Export Listing › Full Archive | CSV… | — | [H14](H.md#h14) | Export the entire archive as CSV. Check the included row count first. |
| Archive › Export Listing › Full Archive | Text… | — | [H14](H.md#h14) | Export the entire archive as plain text. Check the included row count first. |
| Archive › Export Listing › Current View | CSV… | — | [H14](H.md#h14) | Export the current view as CSV. Check the included row count first. |
| Archive › Export Listing › Current View | Text… | — | [H14](H.md#h14) | Export the current view as plain text. Check the included row count first. |
| Archive › Export Listing › Selection | CSV… | — | [H14](H.md#h14) | Export the selection as CSV. Check the included row count first. |
| Archive › Export Listing › Selection | Text… | — | [H14](H.md#h14) | Export the selection as plain text. Check the included row count first. |
| Archive | Export as EML… | — | [H15](H.md#h15) | Export the selected message. Identify incomplete attachments. |
| Archive | Set Password… | — | [H11](H.md#h11) | Review setting, changing or removing protection before saving. |
| Archive | Forget Remembered Password | — | [H21](H.md#h21) | Forget only the active archive credential. |
| Archive | Forget All Remembered Passwords… | — | [J17](J.md#j17) | Confirm clearing ArcForge credentials, then report any failures. |
| Archive | Filename Encoding… | `Shift-Command-E` | [H07](H.md#h07) | Preview a different decoding without rewriting raw names. |
| Archive | Convert Filenames to UTF-8… | — | [H08](H.md#h08) | Stage conversion after checking resulting names and collisions. |
| Archive | ZIP Write Limits… | — | [H09](H.md#h09) | Review the effective limits for this ZIP rewrite. |
| Archive | macOS Metadata in Archives… | — | [H10](H.md#h10) | Review the files and metadata that will be applied. |
| Window | Minimize | `Command-M` | [N02](N.md#n02) | Minimize only the key window. |
| Window | Zoom | — | [N02](N.md#n02) | Use the system window zoom behavior. |
| Window | Activity | `Option-Command-0` | [E03](E.md#e03) | Reveal pending questions and work across documents. |
| Window | Bring All to Front | — | [N02](N.md#n02) | Bring application windows to the front while preserving document ownership. |
| Help | ArcForge Help | `Command-Question Mark` | [K01](K.md#k01) | Open the guide for this edition. |
| Help | Release Notes | — | [K01](K.md#k01) | Show release notes with bundled content preferred. |
| Help | License and Notices | — | [K01](K.md#k01) | Show license and notice documents. |
| Help | Report an Issue… | — | [K01](K.md#k01) | Open a reviewable report without sending it. |
| Help | Copy Diagnostics | — | [K02](K.md#k02) | Copy a local diagnostic summary without secrets. |
| Help | Desktop Setup… | — | [K03](K.md#k03) | Show setup status and available recovery actions. |
| Help | Show Settings File in Finder | — | [K01](K.md#k01) | Reveal the settings file in Finder without changing it. |
