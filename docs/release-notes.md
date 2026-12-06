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
- Temporary copies live in a private folder per session. A decrypted copy of an encrypted entry is removed when its archive closes, and every copy when ArcForge quits; a copy changed in another app is asked about first, with Keep… or Delete. After a crash, the next start offers to recover changed copies or discard them, and never names decrypted files.
- Favorites leave out hidden files as the platform's file manager does; View > Show Hidden Files lists them.
- A file that does not open says why, from its content: empty, not an archive (naming a PDF, an image or other kinds), an incomplete download, a format ArcForge does not read yet, or a damaged archive. The alert offers only what can work for that case, such as Open in Default App or Show in Finder.
- Scan for Entries lists the entries of an incomplete or damaged ZIP from their local headers, read-only and marked as recovered, and extracts the intact ones after checking their CRC.
- A file is read by the signature at its start, never by an archive signature found further in. A program with one ZIP or RAR archive after it opens that archive read-only; an image or other file with an archive appended, or a file with more than one, asks which one to open with one Open As button per interpretation in the platform's alert, and an image with an archive appended can still open in the image's application. Info shows how the archive was read and the other ways it could have been; File > Open As… and the Info card's context menu reopen the file as one of them.
- A RAR volume set opens from any of its volumes, checks every volume before decoding, and names a missing, swapped, duplicated or cut-short one. A missing part can be chosen with Choose File… in the alert, which opens the platform's open panel. Numbered byte splits such as `name.zip.001` and `name.7z.001` open from any part. A split ZIP (`name.z01` … `name.zip`), ZIP64 sets included, opens read only from any of its files, which are read where they are, and names a missing, swapped, repeated or cut-short file. A split ZIP's file that cannot be read with its set, a RAR recovery volume and a volume inside another archive are refused with that reason. New Archive writes RAR volume sets with Volumes… in the review.
- The inspector shows the macOS metadata an archive stores for an item in its `._` file: a macOS Metadata section under the item's properties names the `._` file and lists the Finder info, each extended attribute (Finder tags and download sources in words, property lists as a tree, other values as text or hex) and the resource fork. A `._` file's own Kind is AppleDouble file, and its File tab shows the same groups with the item it describes, No matching item when there is none, or the other `._` files that compete for it; the Hex tab keeps its bytes. Values can be copied, and Export Value… saves a value's bytes through the platform's save panel. Large `._` files are read only when asked, with progress and Cancel.
- Encrypted RAR archives ask for their password in the platform's own prompt and keep it only while the archive is open. A wrong password asks again; Info shows content encryption and header encryption separately. New Archive can set a password for a RAR archive, typed twice, and encrypt the file names too.

### Editing

- Stage renames, deletions, moves between folders, new folders, copies, added files and the archive comment, with Undo and Redo, a staged-changes view and markers on the changed rows.
- Save in place through a verified replacement, or Save As to a new file. Leaving staged edits asks Save, Don't Save or Cancel.
- Move, rename or trash the opened archive file from the toolbar's Move menu and the File menu. A move across volumes copies and verifies the file before removing the original.
- Files made with a large dictionary or window open and extract: `xz --lzma2=dict=1536MiB`, `zstd --long=31`, 7-Zip's `-md=192m` and larger, and 7z archives of more than about 500,000 entries, which the former 256 MiB and 128 MiB decoder limits refused. A decoder takes what the data needs, so a small file with a huge declared dictionary takes little memory. When a file needs more memory than is available, nothing is decoded: the desktop asks once, naming the amount, and `arcforge-cli` and Midnight Commander say how much and take `--max-memory-bytes N`. An automatic preview still takes at most 256 MiB and says why it stopped.
- RAR 7 archives with a dictionary over 4 GiB open, test and extract (#583). A file takes the memory its data needs, at most its dictionary: the RAR 7 sample made with a 4480 MiB dictionary for two text files of about 30 KB reads with that much, where RAR itself needs `-md4480m`. As RAR reads a dictionary over 4 GiB only when `-md` allows it, a file whose window needs more than 4 GiB is asked about first, on the desktop in the same alert that names the amount and with `--max-memory-bytes N` in `arcforge-cli`, even when the memory is there. A dictionary over RAR 7's 64 GiB is refused for that file as unsupported.
- Saving a `.tar.gz` keeps the gzip header's file name and comment whole, at any length, where it cut them to 1,024 bytes and dropped them from a header over about 70 KB. Opening reads a gzip header of any length with progress and Cancel; Info shows the first 1,024 bytes of a long name or comment.
- New Archive's One ZIP per Input… can make each selected file a compressed file of its own instead of a ZIP: Format… in its options chooses gzip, XZ, Zstandard, bzip2, lzip, Brotli or zlib. A selected folder is listed as skipped, and the files already saved stay if the operation stops. `arcforge-cli create --separate-into DIR --format FORMAT` does the same.

### Extraction

- Extract selected items or the whole archive into a new or an existing folder, with a list of existing items and a choice for each.
- Extraction rejects unsafe paths, links, special files and encrypted content, and carries the download mark to extracted files.
- File > macOS Metadata in Archives… chooses what happens to the `._` files that macOS stores beside each item or under `__MACOSX`, in a ZIP, 7z, RAR or TAR alike: Apply to Files sets them as the item's macOS metadata (macOS only, the default there), Keep as ._ Files writes them as ordinary files, and Leave Out skips them (the default on Windows and Linux). With Apply to Files, extracting a file or folder brings its metadata even when its `._` file is not selected. A `._` file that holds more than metadata, has no item or is ambiguous stays an ordinary file. The extraction review names the choice and each member's result. `arcforge-cli extract --apple-double apply|keep|skip` does the same, and `info --entry ID` says what a `._` file describes and holds. The choice saved as macOS Metadata in TAR… carries over.

### Testing and checksums

- Test Archive reads every entry and reports each damaged, unreadable, encrypted or unsupported one without stopping at the first. Problems come up in a native alert that can select the entries, and the inspector shows each entry's result. A listing from Scan for Entries can be tested too, and is never called verified.
- `arcforge-cli test` reports every entry with its own exit codes for damaged, unchecked and incomplete results, `hash` prints a `sha256sum` list of the files' contents, and `hash --check` checks such a list against the archive without extracting it.
- Windows alerts that report a problem show the warning or error icon.
- Test and Compute SHA-256 have no read limit of their own: a test of many hard links to one large TAR member, which reads the member once per link, no longer stops incomplete. `hash --check` reads a list of any size and any number of lines, each up to 256 MiB, longer than any path an archive can hold, from a pipe too, and refuses a list that changes while it is checked. `arcforge-cli test`, `hash` and `hash --check` show a progress line on a terminal.
- A RAR archive with an archive comment over 1 MiB, up to 128 MiB, or file comments over 1 MiB, up to 128 MiB together, opens with the comment shown and can be edited; a save keeps the comments byte for byte. A new RAR comment may be as long as official RAR writes, 256 KB, or 65,522 bytes in a RAR 1.5 or 2.0 archive, where it was held to a ZIP's 65,535 bytes. Midnight Commander lists archives of more than 100,000 paths, its user menu extracts any number of marked archives and its installer edits menu and association files of any size, an archive inside another opens with a 7z header over 2 MiB, and a TAR with more than 1 MiB of zeros after its end marker can be edited. [Size and work limits](reference/limits.md) lists the limits that remain and why.

### Desktop

- Native menus, toolbars, context menus, alerts and file panels on macOS; Win32 context menus and task dialogs on Windows; libadwaita message dialogs attached to the window (zenity when GTK 4 is missing) and portal file panels on Linux.
- View > Appearance follows the system or stays light or dark, and the choice is kept between launches.
- ArcForge reopens as it was left: Favorites and the Inspector shown or hidden, Outline or List, and the window's size (and place on macOS).
- The macOS toolbar can be customized with the standard sheet and shown as icons, icons and text, or text only. View > Hide Toolbar hides it.
- The Help menu opens the documentation, these notes and the license notices, prepares an issue report, copies diagnostics and shows the settings file.
- While an archive opens, the status line says what it is doing, and Stop ends it: looking for an archive after a program, reading each volume of a RAR set (“volume 3 of 6”), checking a RAR 5 password, hashing a ZIP's directory again, and reading the entries of a damaged ZIP with Scan for Entries. Measured on a local disk with 200,000 entries, the archive's own stages showed a new status at least every 112 ms. After reading the archive, the desktop counts the entries it indexes for the list and shows **Finalizing the list…** until the view is ready. A 7z's header, once decoded, is parsed in memory without a report. A compressed TAR shows the bytes it decodes apart from the bytes of the file it reads, with no percentage.

### Command line

- `arcforge-cli` lists, previews, tests, hashes and extracts archives, and renames, deletes, moves, copies, adds files and sets the comment by saving a verified copy, without a display server.
- A file that does not open exits with its own code: 5 empty, 6 not an archive, 7 unsupported format, 8 incomplete, 9 damaged; `--scan-entries` lists and extracts the entries of an incomplete or damaged ZIP.
- `--ask-password` reads an archive password at the terminal without echo, and `--password-stdin` reads it from standard input; a wrong password exits 14 and a missing one 15.
- `--open-as` chooses how a file with an archive inside other content is read, and `--inner ID` opens an archive stored in another, one level per option, through a private temporary copy of only that entry; such archives are read-only. `info` shows the nesting path and how each layer was read. Opening an inner archive has no size, time or depth limit: it keeps 256 MiB free on the temporary folder's volume, can be stopped at any point, and Ctrl+C removes the copy. While the files before the inner archive in a solid 7z or RAR, or the start of a compressed TAR, are decoded, the progress line shows the bytes decoded to reach it; Stop no longer waits for a RAR decoder blocked in a read. A file that needs a choice exits 16; 17 and 18 are kept for a missing or refused companion file such as a volume.
