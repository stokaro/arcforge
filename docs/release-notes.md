# ArcForge release notes

Help > Release Notes opens this file from the installed bundle, so it works offline. Add a line under **Unreleased** for each user-visible change and move the section under a version heading when that version is released.

## Unreleased

No version has been released yet. Development bundles contain the following.

### Browsing and previews

- Open ZIP and ZIP64 archives and browse them as an outline or a flat list, with search, Favorites for folders on disk, and an inspector.
- Preview text and images in small entries, checked against their CRC.
- Choose how legacy filenames are read (CP437, CP850 and others) and review conflicting names before anything is written.
- Export the archive listing as CSV or text.
- Open an entry in its default application, or with another application from Open With, through a temporary copy that keeps the download mark.
- Favorites leave out hidden files as the platform's file manager does; View > Show Hidden Files lists them.

### Editing

- Stage renames, deletions, moves between folders, new folders, copies, added files and the archive comment, with Undo and Redo, a staged-changes view and markers on the changed rows.
- Save in place through a verified replacement, or Save As to a new file. Leaving staged edits asks Save, Don't Save or Cancel.
- Move, rename or trash the opened archive file from the toolbar's Move menu and the File menu. A move across volumes copies and verifies the file before removing the original.

### Extraction

- Extract selected items or the whole archive into a new or an existing folder, with a list of existing items and a choice for each.
- Extraction rejects unsafe paths, links, special files and encrypted content, and carries the download mark to extracted files.

### Desktop

- Native menus, toolbars, context menus, alerts and file panels on macOS; Win32 context menus and task dialogs on Windows; zenity alerts and portal file panels on Linux.
- View > Appearance follows the system or stays light or dark, and the choice is kept between launches.
- The Help menu opens the documentation, these notes and the license notices, prepares an issue report, copies diagnostics and shows the settings file.

### Command line

- `arcforge-cli` lists, previews, tests, hashes and extracts archives, and renames, deletes, moves, copies, adds files and sets the comment by saving a verified copy, without a display server.
