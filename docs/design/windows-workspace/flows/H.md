# H · Maintain, convert, protect and export

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [G · Edit, save and recover](G.md) · [I · Explorer, display and accessibility](I.md)

Design renders · 21 states. Select an ID in the text to follow a transition. The numbers identify states, including alternative outcomes.

- [H01. Test finished without errors](#h01-test-finished-without-errors)
- [H02. Damaged entry in the test report](#h02-damaged-entry-in-the-test-report)
- [H03. Repair a RAR copy](#h03-repair-a-rar-copy)
- [H04. Rebuild missing RAR volumes](#h04-rebuild-missing-rar-volumes)
- [H05. Convert to a new archive](#h05-convert-to-a-new-archive)
- [H06. Review portable cleanup](#h06-review-portable-cleanup)
- [H07. Read a legacy file name](#h07-read-a-legacy-file-name)
- [H08. Stage UTF-8 names and comments](#h08-stage-utf-8-names-and-comments)
- [H09. ZIP write limits](#h09-zip-write-limits)
- [H10. macOS metadata on Windows](#h10-macos-metadata-on-windows)
- [H11. Existing archive password](#h11-existing-archive-password)
- [H12. Set or change a ZIP password](#h12-set-or-change-a-zip-password)
- [H13. Remove protection on save](#h13-remove-protection-on-save)
- [H14. Export a listing by scope](#h14-export-a-listing-by-scope)
- [H15. Export Outlook messages as EML](#h15-export-outlook-messages-as-eml)
- [H16. Move the archive file](#h16-move-the-archive-file)
- [H17. Rename the archive on disk](#h17-rename-the-archive-on-disk)
- [H18. Recycle Bin unavailable](#h18-recycle-bin-unavailable)
- [H19. A move would overwrite a member](#h19-a-move-would-overwrite-a-member)
- [H20. Update and freshen from disk](#h20-update-and-freshen-from-disk)
- [H21. Forget one stored credential](#h21-forget-one-stored-credential)

## H01. Test finished without errors

Choose Test or press Ctrl+T. Read the saved archive, including hidden files, regardless of the current selection.

![ArcForge Windows · H01 · Test finished without errors](H01.png)

Success appears in the status bar and Info. A stopped test reports its actual coverage. Any edit, reload, save or external change clears the result for this version.

## H02. Damaged entry in the test report

Test another copy and expand See details. The report distinguishes damage from a read failure or a file that could not be checked.

![ArcForge Windows · H02 · Damaged entry in the test report](H02.png)

Select damaged entries opens the containing folders, selects the exact records and exposes each failure in Info. Enter or Escape dismisses the report. Offer Repair only with eligible recovery data.

## H03. Repair a RAR copy

Open Repair archive for a RAR with a recovery record, or choose Repair from a damage alert.

![ArcForge Windows · H03 · Repair a RAR copy](H03.png)

Choose a new file. Write the repaired copy and check that a second pass finds nothing left to repair. If the record is absent or insufficient, report the reason and preserve the original.

## H04. Rebuild missing RAR volumes

Open a set like [A10](A.md#a10-missing-volume) with recovery volumes beside it. Rebuild volumes checks all available parts before offering a repair.

![ArcForge Windows · H04 · Rebuild missing RAR volumes](H04.png)

Rebuild only if there are enough usable recovery volumes. Check each reconstructed part before publishing it. Missing parts keep their names. Damaged parts need a separate destination. Cancel leaves no output.

## H05. Convert to a new archive

Choose Convert archive, select 7z and review the proposed output. Resolve any ambiguous names first.

![ArcForge Windows · H05 · Convert to a new archive](H05.png)

Conversion needs explicit consent for lost comments. Keep the action disabled until all losses are accepted. Verify the new archive before publication. Stop discards temporary output and leaves the original open.

## H06. Review portable cleanup

Choose Portable cleanup. Inspect the content of each candidate before proposing a deletion. A matching name alone is insufficient.

![ArcForge Windows · H06 · Review portable cleanup](H06.png)

Stage removals creates one undoable edit. Preserve unpaired, ambiguous, malformed and oversized items. Before Save, recheck every approved record against the same source. If anything changed, ask for a new review.

## H07. Read a legacy file name

Press Ctrl+Shift+E and select one entry, the current selection or the whole archive. Review a fallback against both ZIP headers. Raw recovery is a separate choice.

![ArcForge Windows · H07 · Read a legacy file name](H07.png)

Ctrl+Enter applies the reviewed interpretation without staging edits. Refresh folders and search, preserving IDs. Reset returns the chosen scope to Automatic. Escape restores the previous reading. Writing UTF-8 requires [H08](H.md#h08-stage-utf-8-names-and-comments).

## H08. Stage UTF-8 names and comments

Choose Convert filenames to UTF-8 with the same entry selected. Compare original and proposed bytes, flags and extra fields. Choose the comment encoding explicitly.

![ArcForge Windows · H08 · Stage UTF-8 names and comments](H08.png)

Stage conversion is one undoable edit even when the displayed text is identical. Block unresolved conflicts or unsafe collisions. Save writes both headers. Resetting the reading policy preserves this edit.

## H09. ZIP write limits

Open ZIP write limits from Archive or the Advanced section in [F05](F.md#f05-compression-and-zip-limits). The active profile is marked in the comparison.

![ArcForge Windows · H09 · ZIP write limits](H09.png)

Changing profiles persists for subsequent ZIP writes. Recheck a draft under the new limits. Cancel keeps the current choice. If Save reaches a limit, preserve the original and the staged edits.

## H10. macOS metadata on Windows

Choose macOS metadata in archives. This extraction preference applies across archive formats. The current Windows default is marked.

![ArcForge Windows · H10 · macOS metadata on Windows](H10.png)

Leave out skips verified metadata companions. Keep as ._ files includes their exact bytes in path and conflict checks. Ask defers the choice to each extraction. Ordinary files that only look like sidecars are retained.

## H11. Existing archive password

Choose Set password on an encrypted ZIP. Establish whether the user intends to replace the password or remove protection.

![ArcForge Windows · H11 · Existing archive password](H11.png)

Change opens [H12](H.md#h12-set-or-change-a-zip-password). Remove opens [H13](H.md#h13-remove-protection-on-save). Cancel leaves encryption as it was. Request the current password if needed. A saved credential is managed separately in Settings.

## H12. Set or change a ZIP password

Choose Change password in [H11](H.md#h11-existing-archive-password). For an unprotected ZIP, Set password opens this form directly.

![ArcForge Windows · H12 · Set or change a ZIP password](H12.png)

Stage only when both values match. Save reads protected files using the previous password and checks the new archive with the new one. Failure preserves the original and pending edit. Undo restores the previous choice.

## H13. Remove protection on save

Choose Remove password for an encrypted ZIP. State the affected archive and what a future reader could open.

![ArcForge Windows · H13 · Remove protection on save](H13.png)

Stage removal adds an undoable edit. Save or Save As writes and verifies the unencrypted result. Cancel keeps the existing protection. Never present Forget password as a way to remove encryption.

## H14. Export a listing by scope

Open Archive, then Export listing. Choose Full archive for retained records in archive order, Current view for visible rows in display order, or Selection for unique records and folder descendants.

![ArcForge Windows · H14 · Export a listing by scope](H14.png)

Choose CSV or Text to open the system Save dialog with a suggested name. Preserve staged names, omit staged deletions and include scope and entry IDs. A listing needs a free filename. Escape backs out one level.

## H15. Export Outlook messages as EML

Select an Outlook folder and choose Export as EML. Pick a destination folder for multiple messages, or a filename for a single message.

![ArcForge Windows · H15 · Export Outlook messages as EML](H15.png)

Rebuild messages from stored parts and preserve their folder hierarchy. Assign free names on folder export. Stop keeps completed messages and removes the current partial file. Never replace the Outlook source.

## H16. Move the archive file

Choose File, then Move archive to. This acts on Field notes.zip itself, regardless of which row is selected. Unavailable places stay disabled.

![ArcForge Windows · H16 · Move the archive file](H16.png)

Pick a location or Other folder. Resolve pending edits through [G06](G.md#g06-close-with-unsaved-edits) first. Verify cross-volume copies before removing the source and update Recents on success. Edit places opens [J08](J.md#j08-pinned-places-and-unavailable-drives). Rename archive opens [H17](H.md#h17-rename-the-archive-on-disk).

## H17. Rename the archive on disk

Choose Rename archive from File. The system Save dialog starts in the archive’s folder with its current name selected. Type a new stem.

![ArcForge Windows · H17 · Rename the archive on disk](H17.png)

Retain the original extension if omitted. Check destination conflicts and update the window path and Recents after success. Escape cancels the rename. Use F2 on a member for [G03](G.md#g03-rename-in-the-file-list) instead.

## H18. Recycle Bin unavailable

Choose Move to Recycle Bin for an archive on a drive without a bin. Require a separate Windows confirmation before any permanent deletion.

![ArcForge Windows · H18 · Recycle Bin unavailable](H18.png)

Cancel is the safe default and leaves the archive open. With a normal Recycle Bin, use the Windows shell so Explorer can undo the move. Close the archive and remove the recent path only on success.

## H19. A move would overwrite a member

Drag Alpine lake.png and Blue hour.png onto Photos as in [G23](G.md#g23-move-entries-within-an-archive). One destination name is already in use. The entire two-file move is refused before staging.

![ArcForge Windows · H19 · A move would overwrite a member](H19.png)

Close restores both selected source rows and the previous history. Rename one of the files or pick another folder to retry. The archive on disk and the existing destination file stay intact.

## H20. Update and freshen from disk

Choose Archive, then Update from disk. Update adds new files and replaces older copies. Freshen only updates files already present. The folder variants keep the folder name.

![ArcForge Windows · H20 · Update and freshen from disk](H20.png)

A file or folder picker feeds the same preflight as [G01](G.md#g01-review-files-to-add). Synchronize folder compares one directory against the archive scope and opens [G02](G.md#g02-synchronize-one-folder). No disk changes occur during review.

## H21. Forget one stored credential

Open Archive for the current archive with a remembered password. Choose Forget remembered password.

![ArcForge Windows · H21 · Forget one stored credential](H21.png)

Remove just the stored credential on this Windows account. Leave encryption, current access and all other saved passwords intact. Reopening requires a password. Forget all is a separate action in [J17](J.md#j17-forget-every-saved-password).

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [G · Edit, save and recover](G.md) · [I · Explorer, display and accessibility](I.md) · [Icon credits](NOTICES.md)
