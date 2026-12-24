# Edits in an archive folder in Explorer

**Decision, December 24, 2026.** Archive folders in Explorer stay read-only.
To change a file, extract it, edit it and choose **Update from disk**, or use
**Open in default app**. Both show the change before it reaches the archive,
and both keep the safe save. ArcForge does not collect edits from the folder
itself: after most kinds of save Windows does not say which entry a file
belongs to, and never when the save has ended. This answers
[#911](https://github.com/stokaro/arcforge/issues/911).

The [probe](https://github.com/stokaro/arcforge/tree/e88f752377920795fb20893ee0a087e4b3a45b04/research/explorer-writeback)
made a writable folder like ArcForge's, with the same Cloud Files flags, and
let real programs save in it. Then it did the same in the folder that
ArcForge ships. It ran on hosted Windows Server 2025 (x64, build 26100) and
Windows 11 (ARM64, build 26200), once as an administrator and once as an
ordinary user.

Both systems gave the same results for the ways to write a file, for Vim and
for Explorer. The results for Notepad, Notepad++, Visual Studio Code and
LibreOffice are from x64 only. On the ARM64 machine the first three did not
get the keyboard, and the installer of LibreOffice did not end.

## What a save looks like

ArcForge puts the number of the archive entry on each file of the folder.
This table shows what is left of it after a save.

| Saved by | Entry number afterwards | What ArcForge gets |
| --- | --- | --- |
| Notepad, Notepad++, Vim, Visual Studio Code, a program that writes in place | Stays, the file is marked as changed | Open and close |
| A program that empties the file and writes it again | Gone | Nothing |
| A program that writes a new file and renames it over the old one | Gone | Nothing |
| `ReplaceFile`, and the renames that Microsoft describes for Word | Moves to the backup, the new file has none | A rename and maybe a deletion of the entry |
| LibreOffice Writer | The same | The same |
| Explorer, "Replace the file" | Gone | Nothing |
| Explorer, rename | Stays | A rename |
| Explorer, delete or move out | Goes with the file | A read, then the file is no longer there |

"Nothing" means no request and no notification for the provider. Only a
general watch on the folder shows that something with this name changed.
Word itself was not installed. The probe repeated the renames that
[Microsoft describes](https://support.microsoft.com/kb/211632).

More that stands in the way:

- **No end of a save.** A file without an entry number sends no close. The
  watch reports the first write and the last one alike.
- **Files in between.** During a save there are lock files and copies such
  as `.~lock.Letter.odt#`, `lu7476c22b.tmp`, `~WRD0000.tmp` and
  `Notes.txt~`. A program that crashes leaves them.
- **Full disk.** A program that empties the file first leaves a file of 0
  bytes. An immediate write-back would store that in the archive.

## The three ways

| | Stay read-only | Explicit import | Staged write-back |
| --- | --- | --- | --- |
| Editor saves | Refused. Notepad offers Save As, Notepad++ says that saving failed, LibreOffice opens the file as read-only | Any program can save, the files are ordinary ones | Entry must be found by name for most programs |
| Rename and delete | Refused | Rename in ArcForge. **Synchronize folder** finds deleted files | A move out of the folder and a deletion look alike |
| Archive changed meanwhile | The folder closes | The review lists what it will replace. Save stops when the archive has changed on the disk | `CfUpdatePlaceholder` refuses an open or edited file only when it is asked to check. Without that it replaced a saved edit |
| Cancel | Nothing to cancel | Before staging, in the review. After it, with Undo | Needs a review for a folder that other programs still write to |
| Low disk space | Reads stop with 256 MiB left | Save stops with 256 MiB left, and the archive stays as it was | Files of 0 bytes, see above |
| Crash | Only ArcForge's copies are lost | The extracted files stay where they are | Edited files stay on the disk, unread ones fail until the next start |
| Unmount with changes | Nothing to lose | Does not apply | Closing must wait for an answer about each edited file |

Explicit import already ships, so the first two columns are what ArcForge
does. The third would add a second way to stage edits that is less certain
than the first.

## The folder that ships

As an ordinary user, none of the 16 attempts on x64 and none of the 12 on
ARM64 changed anything in it: the saves, renames, moves and deletions above. The archive stayed the same byte
for byte.

A program that runs as an administrator with the backup privilege turned on
skips the permissions. Everything started from an elevated Git Bash is such
a program. Vim and Visual Studio Code could save in the folder from there,
and Python could rename and delete. The archive stayed the same here too.
ArcForge keeps such an edit when the folder closes. It names the file and the
place, and removes the rest
([#1013](https://github.com/stokaro/arcforge/issues/1013)).

## Before any writes

Turning on writes needs evidence for all of these, on x64 and ARM64, as an
ordinary user, with the programs above and with Microsoft Office:

1. Each saved file finds its entry again after a replacement, also with two
   programs at once and after a rename of a folder.
2. ArcForge knows that a save has ended, and never stages a file of 0 bytes
   or half a file, also on a full disk.
3. Lock files, backups and files in between never reach the review.
4. Closing the folder, quitting, a crash and signing out keep every edit
   that is not in the archive yet, and say where it is.
5. A changed archive, staged edits in the window and edits in the folder meet
   in the existing review. Nothing is staged without it.
6. The archive is written by the existing safe save only.
