# Commands, menus and shortcuts

Every command is in a menu, with its shortcut beside it. The toolbar, the context menus and the shortcuts run the same commands, and a menu item is available exactly when its command can run. The tables below are written by a test from the menus of each system, so they cannot drift from the application. To update them after a change, run the test on that system with `ARCFORGE_UPDATE_COMMAND_DOCS=1`:

```sh
# Windows and Linux
ARCFORGE_UPDATE_COMMAND_DOCS=1 cargo test -p arcforge-ui-egui --lib commands_document
# macOS
ARCFORGE_UPDATE_COMMAND_DOCS=1 cargo test -p arcforge-platform-macos --test form_window commands_document
```

These are the desktop's commands; `afc commands` lists the command-line program's, and [automation](automation.md#command-line-contract) has its contract.

To look up a command by what it does, use **Help > Find a Command…** on Windows and Linux (Ctrl+Shift+P). It searches names, menus and common synonyms such as "unzip", and runs the command. On macOS the search field in the Help menu finds a command by its name.

Some titles change with the state: Show Toolbar and Hide Toolbar, or Show Inspector and Hide Inspector. The tables show them as a new window without an archive has them. On Windows and Linux, **File > Move Archive To** also lists Documents, Desktop, Downloads and the folders you added to Files. [Why the shortcuts are what they are](reference/betterzip-6.md#settings-activity-and-find-a-command) records where they differ from Finder, File Explorer or BetterZip.

The tables show ArcForge Ultimate. On macOS the menus have only the commands of the [level that you have](levels.md), and they change with it while ArcForge runs. **ArcForge Pro and Ultimate…** is there in an app that has a store, so not in the build that GitHub publishes, which has the free level.

## macOS

Use **Command-Comma** to open Settings and **Command-F** to search.
Try `quarantine` to find **Leave out the download mark**. Up and Down
show the matching pages while you keep typing. The window subtitle names
the current match. Escape clears the search
and returns to the previous page. Return takes you to the matching control
without changing it. Command-W closes Settings and returns to the document.

**File › Open as Folder in Finder** opens a read-only volume in Finder.
**File › Archive Folders** lists the open ones, each with **Show in Finder**
and **Eject**, and with **Stop Reading** while a program waits for a file. See
[Archive folders on macOS](automation.md#read-an-archive-as-a-folder-on-macos).
If the installation cannot attach a volume, the File menu hides **Archive
Folders**. In the App Store edition, the disabled **Open as Folder in
Finder** command explains the available alternatives.

<!-- commands: macos -->

| Menu | Command | Shortcut |
| --- | --- | --- |
| ArcForge | About ArcForge |  |
| ArcForge | Settings… | Command-Comma |
| ArcForge | ArcForge Pro and Ultimate… |  |
| ArcForge | Install Command-Line Tool… |  |
| ArcForge | Remove Command-Line Tool… |  |
| ArcForge | Install Spotlight Importer… |  |
| ArcForge | Remove Spotlight Importer… |  |
| ArcForge | Hide ArcForge | Command-H |
| ArcForge | Hide Others | Option-Command-H |
| ArcForge | Show All |  |
| ArcForge | Quit ArcForge | Command-Q |
| File | New Archive… | Command-N |
| File | New Window | Option-Command-N |
| File › New Archive with Preset | Edit Presets… |  |
| File | Open… | Command-O |
| File | Open by Path… |  |
| File › Open Recent | Clear Recent Archives |  |
| File | Open As… |  |
| File | Open as Folder in Finder |  |
| File › Archive Folders | No Open Folders |  |
| File | Quick Look | Command-Y |
| File | Close Archive | Command-W |
| File | Save | Command-S |
| File | Save As… | Shift-Command-S |
| File | Rename… |  |
| File | Move To… |  |
| File | Revert to Saved |  |
| File | Direct Mode |  |
| File | Collect Copied Files |  |
| File | New Archive from Collection… |  |
| File | Clear Collection |  |
| File | Cancel Operation | Command-Period |
| Edit | Undo | Command-Z |
| Edit | Redo | Shift-Command-Z |
| Edit | Cut | Command-X |
| Edit | Copy | Command-C |
| Edit | Paste | Command-V |
| Edit | Rename… |  |
| Edit | Delete Selected |  |
| Edit | Select All | Command-A |
| Edit | Deselect All | Option-Command-A |
| Edit | Select by Filter… |  |
| Edit | Find… | Command-F |
| Edit | Search in Files | Option-Command-F |
| View | as Outline | Command-2 |
| View | as List | Command-1 |
| View | as Columns | Command-3 |
| View | as Icons | Command-4 |
| View | as Flat List | Command-5 |
| View | Preview Selected |  |
| View | Browse Images in Full Screen |  |
| View | Folders First |  |
| View › Sort By | Archive Order |  |
| View › Sort By | Name |  |
| View › Sort By | Modified |  |
| View › Sort By | Size |  |
| View › Sort By | Kind |  |
| View › Sort By | Packed |  |
| View › Sort By | Ratio |  |
| View › Sort By | Attributes |  |
| View › Sort By | Path |  |
| View › Sort By | CRC-32 |  |
| View › Sort By | Comment |  |
| View › Sort By | Index |  |
| View › Sort By | Status |  |
| View › Sort By | Total Size |  |
| View › Sort By | Method |  |
| View › Sort By | Ascending |  |
| View › Sort By | Descending |  |
| View › Columns | Auto Size Columns |  |
| View › Columns | Name |  |
| View › Columns | Modified |  |
| View › Columns | Size |  |
| View › Columns | Kind |  |
| View › Columns | Packed |  |
| View › Columns | Ratio |  |
| View › Columns | Attributes |  |
| View › Columns | Path |  |
| View › Columns | CRC-32 |  |
| View › Columns | Comment |  |
| View › Columns | Index |  |
| View › Columns | Status |  |
| View › Columns | Total Size |  |
| View › Columns | Method |  |
| View | Large List Icons |  |
| View | Only Staged Changes |  |
| View | Show Sidebar | Command-B |
| View | Show Inspector | Command-I |
| View › Inspector | Overview |  |
| View › Inspector | Information |  |
| View › Inspector | Hex |  |
| View | Focus Previous Pane | Option-Command-Left Arrow |
| View | Focus Next Pane | Option-Command-Right Arrow |
| View | Show Hidden Files | Shift-Command-Period |
| View | Refresh Sidebar |  |
| View | Toolbar Icons Only |  |
| View | Toolbar Icons and Text |  |
| View | Toolbar Text Only |  |
| View | Hide Toolbar | Option-Command-T |
| View | Customize Toolbar… |  |
| View › Appearance | System |  |
| View › Appearance | Light |  |
| View › Appearance | Dark |  |
| View | Enter Full Screen | Control-Command-F |
| Go | Back | Command-[ |
| Go | Forward | Command-] |
| Go | Open | Command-Down Arrow |
| Go | Enclosing Folder | Command-Up Arrow |
| Archive | Extract All… | Command-R |
| Archive | Extract Selected… | Shift-Command-R |
| Archive › Extract with Preset | Edit Presets… |  |
| Archive | New Folder | Shift-Command-N |
| Archive | Add Files… | Command-D |
| Archive | Add Folder… |  |
| Archive › Update from Disk | Update Files… |  |
| Archive › Update from Disk | Update Folder… |  |
| Archive › Update from Disk | Freshen Files… |  |
| Archive › Update from Disk | Freshen Folder… |  |
| Archive › Update from Disk | Synchronize Folder… |  |
| Archive | Test Archive | Command-T |
| Archive | Repair Archive… |  |
| Archive | Rebuild Volumes… |  |
| Archive | Convert Archive… |  |
| Archive | Portable Cleanup… |  |
| Archive › Export Listing › Full Archive | CSV… |  |
| Archive › Export Listing › Full Archive | Text… |  |
| Archive › Export Listing › Current View | CSV… |  |
| Archive › Export Listing › Current View | Text… |  |
| Archive › Export Listing › Selection | CSV… |  |
| Archive › Export Listing › Selection | Text… |  |
| Archive | Export as EML… |  |
| Archive | Set Password… |  |
| Archive | Forget Remembered Password |  |
| Archive | Forget All Remembered Passwords… |  |
| Archive | Filename Encoding… | Shift-Command-E |
| Archive | Convert Filenames to UTF-8… |  |
| Archive | ZIP Write Limits… |  |
| Archive | macOS Metadata in Archives… |  |
| Window | Minimize | Command-M |
| Window | Zoom |  |
| Window | Activity | Option-Command-0 |
| Window | Bring All to Front |  |
| Help | ArcForge Help | Command-Question Mark |
| Help | Release Notes |  |
| Help | License and Notices |  |
| Help | Report an Issue… |  |
| Help | Copy Diagnostics |  |
| Help | Desktop Setup… |  |
| Help | Show Settings File in Finder |  |

<!-- end -->

## Windows

With the Windows archive list focused, **Home** and **End** select the first and last visible records in the current view or column. **Page Up** and **Page Down** move by a screen with one row of overlap. Hold **Shift** to extend the selection. Text fields keep their editing keys.

**Alt** or **F10** reveals the menu headings. Left and Right change groups. Down opens the current group, and Escape dismisses the active surface. The **More commands** button also includes the menu hierarchy, Settings, Activity and Find a command. Hiding or editing the toolbar keeps these commands available by keyboard. **Ctrl+,** opens Settings in the workspace. Its search is separate from the archive and Files searches.

**F11** or **View › Enter full screen** fills the monitor with the current document. Press **F11** again or choose **View › Exit full screen** to return. **Browse images in full screen** opens the separate image viewer. **Help › About ArcForge** shows the edition, version and architecture in a Windows dialog.

The Extract button prepares a review for the selection, filtered results or the whole archive. The arrow includes explicit scopes, available presets and pinned destinations. **Browse** changes the parent using the system folder picker. The action in the review pane applies to the displayed plan. See the [Windows route comparison](verification/windows-workspace.md).

**File › Open as folder** opens a read-only view in Explorer. When a view
is available, **File › Archive folders** lists the open views and offers
**Open folder** and **Close folder** for each. See [Windows archive
folders](automation.md#read-an-archive-as-a-folder-on-windows).

<!-- commands: windows -->

| Menu | Command | Shortcut |
| --- | --- | --- |
| File | New archive… | Ctrl+N |
| File | New window | Ctrl+Alt+N |
| File › New archive with preset | Edit presets… |  |
| File | Open archive… | Ctrl+O |
| File | Open by path… |  |
| File | Open as… |  |
| File | Open as folder |  |
| File | Close archive | Ctrl+W |
| File | Save | Ctrl+S |
| File | Save as… | Ctrl+Shift+S |
| File | Revert to saved |  |
| File | Rename archive… |  |
| File › Move archive to | Move to Recycle Bin |  |
| File › Move archive to | Other folder… |  |
| File › Move archive to | Edit places… |  |
| File | Direct mode |  |
| File | Collect copied files |  |
| File | New archive from collection… |  |
| File | Clear collection |  |
| File | Settings… | Ctrl+, |
| File | Cancel operation |  |
| File | Exit |  |
| Edit | Undo | Ctrl+Z |
| Edit | Redo | Ctrl+Y |
| Edit | Cut | Ctrl+X |
| Edit | Copy | Ctrl+C |
| Edit | Paste | Ctrl+V |
| Edit | Rename… | F2 |
| Edit | Delete | Delete |
| Edit | Select all | Ctrl+A |
| Edit | Select none |  |
| Edit | Select by filter… |  |
| Edit | Search archive | Ctrl+F |
| Edit | Search in Files | Ctrl+Shift+F |
| View | Outline | Ctrl+2 |
| View | Full paths | Ctrl+1 |
| View | Flat list | Ctrl+5 |
| View | Columns | Ctrl+3 |
| View | Icons | Ctrl+4 |
| View | Preview selected |  |
| View | Open preview window | Space |
| View | Browse images in full screen |  |
| View | Large list icons |  |
| View › Sort by | Archive order |  |
| View › Sort by | Name |  |
| View › Sort by | Modified |  |
| View › Sort by | Size |  |
| View › Sort by | Kind |  |
| View › Sort by | Packed |  |
| View › Sort by | Ratio |  |
| View › Sort by | Attributes |  |
| View › Sort by | Path |  |
| View › Sort by | CRC-32 |  |
| View › Sort by | Comment |  |
| View › Sort by | Index |  |
| View › Sort by | Status |  |
| View › Sort by | Total size |  |
| View › Sort by | Method |  |
| View › Sort by | Ascending |  |
| View › Sort by | Descending |  |
| View › Sort by | Folders first |  |
| View › Visible columns | Auto size columns |  |
| View › Visible columns | Name |  |
| View › Visible columns | Modified |  |
| View › Visible columns | Size |  |
| View › Visible columns | Kind |  |
| View › Visible columns | Packed |  |
| View › Visible columns | Ratio |  |
| View › Visible columns | Attributes |  |
| View › Visible columns | Path |  |
| View › Visible columns | CRC-32 |  |
| View › Visible columns | Comment |  |
| View › Visible columns | Index |  |
| View › Visible columns | Status |  |
| View › Visible columns | Total size |  |
| View › Visible columns | Method |  |
| View | Only staged changes |  |
| View | Files pane | Ctrl+B |
| View | Info and preview |  |
| View › Inspector tab | Preview |  |
| View › Inspector tab | Info |  |
| View › Inspector tab | Hex |  |
| View | Hidden items |  |
| View | Refresh Files pane | F5 |
| View › Appearance | Use system setting |  |
| View › Appearance | Light |  |
| View › Appearance | Dark |  |
| View | Customize toolbar… |  |
| View | Focus previous pane | Shift+F6 |
| View | Focus next pane | F6 |
| View | Hide toolbar |  |
| View | Activity | Ctrl+J |
| View | Enter full screen | F11 |
| Go | Back | Alt+Left |
| Go | Forward | Alt+Right |
| Go | Open | Enter |
| Go | Enclosing folder | Alt+Up |
| Archive | Extract all… |  |
| Archive | Extract selected… |  |
| Archive › Extract with preset | Edit presets… |  |
| Archive | New folder | Ctrl+Shift+N |
| Archive | Add files… | Ctrl+D |
| Archive | Add folder… |  |
| Archive › Update from disk | Update files… |  |
| Archive › Update from disk | Update folder… |  |
| Archive › Update from disk | Freshen files… |  |
| Archive › Update from disk | Freshen folder… |  |
| Archive › Update from disk | Synchronize folder… |  |
| Archive | Test archive | Ctrl+T |
| Archive | Repair archive… |  |
| Archive | Rebuild volumes… |  |
| Archive | Convert archive… |  |
| Archive | Portable cleanup… |  |
| Archive › Export listing › Full archive | CSV… |  |
| Archive › Export listing › Full archive | Text… |  |
| Archive › Export listing › Current view | CSV… |  |
| Archive › Export listing › Current view | Text… |  |
| Archive › Export listing › Selection | CSV… |  |
| Archive › Export listing › Selection | Text… |  |
| Archive | Export as EML… |  |
| Archive | Set password… |  |
| Archive | Filename encoding… |  |
| Archive | Convert filenames to UTF-8… |  |
| Archive | ZIP write limits… |  |
| Archive | macOS metadata in archives… |  |
| Help | View help | F1 |
| Help | Release notes |  |
| Help | License and notices |  |
| Help | Report an issue… |  |
| Help | Copy diagnostics |  |
| Help | Desktop setup… |  |
| Help | Open settings file location |  |
| Help | Find a command… | Ctrl+Shift+P |
| Help | About ArcForge |  |

<!-- end -->

## Linux

**File › Open as Folder** opens the saved archive read-only in the file
manager. Protected archives ask whether to share decrypted files with
other apps. See [the choices and their lifetime](automation.md#choose-whether-to-share-protected-files).
**File › Mounted Archives** lists folders opened from the desktop
or with `afc mount`. Each has **Open Folder** and **Unmount**. Close files
in a folder before unmounting it. See [Archive folders](automation.md#read-an-archive-as-a-folder-on-linux)
for the requirements and limits.

<!-- commands: linux -->

| Menu | Command | Shortcut |
| --- | --- | --- |
| File | New Archive… | Ctrl+N |
| File | New Window | Ctrl+Alt+N |
| File › New Archive with Preset | Edit Presets… |  |
| File | Open Archive… | Ctrl+O |
| File | Open by Path… |  |
| File | Open As… |  |
| File | Open as Folder |  |
| File | Close Archive | Ctrl+W |
| File | Save | Ctrl+S |
| File | Save As… | Ctrl+Shift+S |
| File | Revert to Saved |  |
| File | Rename Archive… |  |
| File › Move Archive To | Move to Trash |  |
| File › Move Archive To | Other Folder… |  |
| File › Move Archive To | Edit Places… |  |
| File | Direct Mode |  |
| File | Collect Copied Files |  |
| File | New Archive from Collection… |  |
| File | Clear Collection |  |
| File | Cancel Operation |  |
| File | Quit | Ctrl+Q |
| Edit | Undo | Ctrl+Z |
| Edit | Redo | Ctrl+Shift+Z |
| Edit | Cut | Ctrl+X |
| Edit | Copy | Ctrl+C |
| Edit | Paste | Ctrl+V |
| Edit | Rename… | F2 |
| Edit | Delete | Delete |
| Edit | Select All | Ctrl+A |
| Edit | Select None |  |
| Edit | Select by Filter… |  |
| Edit | Search Archive | Ctrl+F |
| Edit | Search in Files | Ctrl+Shift+F |
| Edit (except Plasma) | Preferences… | Ctrl+, |
| View | Outline | Ctrl+2 |
| View | Full Paths | Ctrl+1 |
| View | Flat List | Ctrl+5 |
| View | Columns | Ctrl+3 |
| View | Icons | Ctrl+4 |
| View | Preview Selected |  |
| View | Open Preview Window | Space |
| View | Browse Images in Full Screen |  |
| View | Large List Icons |  |
| View | Folders First |  |
| View › Sort By | Archive Order |  |
| View › Sort By | Name |  |
| View › Sort By | Modified |  |
| View › Sort By | Size |  |
| View › Sort By | Kind |  |
| View › Sort By | Ratio |  |
| View › Sort By | Ascending |  |
| View › Sort By | Descending |  |
| View › Visible Columns | Auto Size Columns |  |
| View › Visible Columns | Name |  |
| View › Visible Columns | Modified |  |
| View › Visible Columns | Size |  |
| View › Visible Columns | Kind |  |
| View › Visible Columns | Packed |  |
| View › Visible Columns | Ratio |  |
| View › Visible Columns | Attributes |  |
| View › Visible Columns | Path |  |
| View › Visible Columns | CRC-32 |  |
| View › Visible Columns | Comment |  |
| View › Visible Columns | Index |  |
| View › Visible Columns | Status |  |
| View › Visible Columns | Total Size |  |
| View › Visible Columns | Method |  |
| View | Only Staged Changes |  |
| View | Files Pane | Ctrl+B |
| View | Info and Preview |  |
| View › Inspector Tab | File |  |
| View › Inspector Tab | Info |  |
| View › Inspector Tab | Hex |  |
| View | Hidden Items | Ctrl+H |
| View | Refresh Files Pane | F5 |
| View › Appearance | Follow System Style |  |
| View › Appearance | Light |  |
| View › Appearance | Dark |  |
| View | Customize Toolbar… |  |
| View | Focus Previous Pane | Shift+F6 |
| View | Focus Next Pane | F6 |
| View | Hide Toolbar |  |
| View | Activity | Ctrl+J |
| Go | Back | Alt+Left |
| Go | Forward | Alt+Right |
| Go | Open | Enter |
| Go | Enclosing Folder | Alt+Up |
| Archive | Extract All… |  |
| Archive | Extract Selected… |  |
| Archive › Extract with Preset | Edit Presets… |  |
| Archive | New Folder | Ctrl+Shift+N |
| Archive | Add Files… | Ctrl+D |
| Archive | Add Folder… |  |
| Archive › Update from Disk | Update Files… |  |
| Archive › Update from Disk | Update Folder… |  |
| Archive › Update from Disk | Freshen Files… |  |
| Archive › Update from Disk | Freshen Folder… |  |
| Archive › Update from Disk | Synchronize Folder… |  |
| Archive | Test Archive | Ctrl+T |
| Archive | Repair Archive… |  |
| Archive | Rebuild Volumes… |  |
| Archive | Convert Archive… |  |
| Archive | Portable Cleanup… |  |
| Archive › Export Listing › Full Archive | CSV… |  |
| Archive › Export Listing › Full Archive | Text… |  |
| Archive › Export Listing › Current View | CSV… |  |
| Archive › Export Listing › Current View | Text… |  |
| Archive › Export Listing › Selection | CSV… |  |
| Archive › Export Listing › Selection | Text… |  |
| Archive | Export as EML… |  |
| Archive | Set Password… |  |
| Archive | Filename Encoding… |  |
| Archive | Convert Filenames to UTF-8… |  |
| Archive | ZIP Write Limits… |  |
| Archive | macOS Metadata in Archives… |  |
| Settings (Plasma) | Configure ArcForge… | Ctrl+, |
| Help | Help | F1 |
| Help | Release Notes |  |
| Help | License and Notices |  |
| Help | Report an Issue… |  |
| Help | Copy Diagnostics |  |
| Help | Desktop Setup… |  |
| Help | Show Settings File |  |
| Help | Find a Command… | Ctrl+Shift+P |

<!-- end -->
