# G · Edit, save and recover

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [F · Create an archive](F.md) · [H · Maintain, convert, protect and export](H.md)

Design renders · 24 states. Select an ID in the text to follow a transition. The numbers identify states, including alternative outcomes.

- [G01. Review files to add](#g01-review-files-to-add)
- [G02. Synchronize one folder](#g02-synchronize-one-folder)
- [G03. Rename in the file list](#g03-rename-in-the-file-list)
- [G04. Only staged changes](#g04-only-staged-changes)
- [G05. Undo and redo](#g05-undo-and-redo)
- [G06. Close with unsaved edits](#g06-close-with-unsaved-edits)
- [G07. Changed on disk](#g07-changed-on-disk)
- [G08. Direct Mode confirmation](#g08-direct-mode-confirmation)
- [G09. Direct Mode interrupted](#g09-direct-mode-interrupted)
- [G10. A change from another app](#g10-a-change-from-another-app)
- [G11. Keep the edit separately](#g11-keep-the-edit-separately)
- [G12. Save a nested ZIP](#g12-save-a-nested-zip)
- [G13. Publish the enclosing ZIP](#g13-publish-the-enclosing-zip)
- [G14. Recover an interrupted session](#g14-recover-an-interrupted-session)
- [G15. Save As and review replacement](#g15-save-as-and-review-replacement)
- [G16. Revert to saved](#g16-revert-to-saved)
- [G17. Archive comment draft](#g17-archive-comment-draft)
- [G18. Copy and paste in the same archive](#g18-copy-and-paste-in-the-same-archive)
- [G19. Stage a deletion and restore it](#g19-stage-a-deletion-and-restore-it)
- [G20. Create and name a folder](#g20-create-and-name-a-folder)
- [G21. Direct Mode after a verified save](#g21-direct-mode-after-a-verified-save)
- [G22. Read-only child archive](#g22-read-only-child-archive)
- [G23. Move entries within an archive](#g23-move-entries-within-an-archive)
- [G24. Cut and paste between two archive windows](#g24-cut-and-paste-between-two-archive-windows)

## G01. Review files to add

Press Ctrl+D or choose Add files. Pick two items while the archive root is open. The folder shown here is the exact target.

![ArcForge Windows · G01 · Review files to add](G01.png)

Stage both files in one operation. Show a plus marker and leave Packed and Ratio blank with a dash until Save rechecks the originals. Cancel returns to the previous selection.

## G02. Synchronize one folder

Select Illustrations and choose Update from Disk, then Synchronize. Pick a disk folder to compare against the selected folder.

![ArcForge Windows · G02 · Synchronize one folder](G02.png)

Review every difference, paging long plans. Cancel makes no changes. Stage 3 changes applies the additions, replacements and removals as a single Undo step. Skipped items stay untouched.

## G03. Rename in the file list

Choose Alpine lake.png and press F2. Only the name stem is selected initially. Type Braies.

![ArcForge Windows · G03 · Rename in the file list](G03.png)

Enter stages the name and follows its row to the new sort position. Escape restores the original. A duplicate reopens this field with the typed value and the reason. Ctrl+Z edits the text until focus returns to the list.

## G04. Only staged changes

After Enter in [G03](G.md#g03-rename-in-the-file-list), choose the rename count in the change bar. Only the changed row and its open parent remain visible.

![ArcForge Windows · G04 · Only staged changes](G04.png)

Show all restores prior expansion and scroll. Undo clears the last edit and turns the filter off in [G05](G.md#g05-undo-and-redo). Save writes and verifies the archive. Closing before saving opens [G06](G.md#g06-close-with-unsaved-edits).

## G05. Undo and redo

Focus the list and undo the only staged rename. Open the Edit menu. The asterisk, change marker and filter are gone.

![ArcForge Windows · G05 · Undo and redo](G05.png)

Ctrl+Y reapplies the rename. A new edit starts a new history branch. Revert to Saved asks before dropping unsaved edits and clears history only when reload succeeds.

## G06. Close with unsaved edits

Close a window with the pending rename or try to open another archive. One decision blocks repeated close requests.

![ArcForge Windows · G06 · Close with unsaved edits](G06.png)

Enter or Alt+S saves before continuing once. Alt+N discards. Escape returns to the same selection and history. Cancelled or failed saves leave the window open and abandon the close request.

## G07. Changed on disk

Try Save after another application changed Field notes.zip. Refuse the overwrite and keep the pending edit available.

![ArcForge Windows · G07 · Changed on disk](G07.png)

Reopen checks whether the staged edit still applies. Keep it when the metadata revision matches. Ask before discarding if headers changed or the file disappeared. Cancelling leaves the document intact.

## G08. Direct Mode confirmation

Choose Direct Mode from File for this editable ZIP. The mode starts off for each archive.

![ArcForge Windows · G08 · Direct Mode confirmation](G08.png)

Resolve earlier edits with Save, Don’t save or Cancel first. Turn on enables automatic verified saves for future edits and a persistent status. Cancel leaves normal staging enabled.

## G09. Direct Mode interrupted

Rename a file with Direct Mode enabled. Another app has the archive locked. The save stops before it can replace the original.

![ArcForge Windows · G09 · Direct Mode interrupted](G09.png)

Close the conflicting handle and Save retries the edit. The next edit also retries it. Revert to Saved asks before discarding. A successful direct save preserves selection, scroll and expansion.

## G10. A change from another app

Open Blue hour.png in Paint and save it there. Ask once after consecutive checks of the temporary copy agree.

![ArcForge Windows · G10 · A change from another app](G10.png)

Update rechecks the approved file and stages its bytes against the original entry, even after a pending move. Not now asks on the next change. Stop watching leaves the copy for recovery. Redact names of decrypted files.

## G11. Keep the edit separately

The archive has changed on disk while a working copy is still open in Paint. Explain why the original entry cannot be updated.

![ArcForge Windows · G11 · Keep the edit separately](G11.png)

Keep opens the system Save dialog for a new file, checks the approved copy and leaves the working file intact. Cancel preserves the decision. Use this branch after Save As when the watch still belongs to the old archive.

## G12. Save a nested ZIP

Edit the complete Field notes.zip inside Delivery.zip. Save and Save As both request a new child file in the Windows Save dialog.

![ArcForge Windows · G12 · Save a nested ZIP](G12.png)

Cancel keeps the current child and its edits. Save verifies a new copy, then stages it against the exact entry in Delivery.zip and returns to [G13](G.md#g13-publish-the-enclosing-zip). A parent conflict leaves the verified copy at the chosen path and reports it.

## G13. Publish the enclosing ZIP

The checked child copy is now a pending replacement in Delivery.zip. Restore the parent view, focus the exact entry and show where the separate copy was written.

![ArcForge Windows · G13 · Publish the enclosing ZIP](G13.png)

Save commits this level. Undo removes just the replacement and keeps the separate file. Repeat once per enclosing archive. Even if Close started the child save, leave this window open for the parent decision.

## G14. Recover an interrupted session

Launch ArcForge after an interrupted session with a changed image and one decrypted copy. Show decrypted items only as counts under their archive.

![ArcForge Windows · G14 · Recover an interrupted session](G14.png)

Recover moves the files to a chosen folder without replacing anything. Discard deletes the offered copies. Cancel asks again at the next start. Leave live sessions alone and identify any folder that could not be cleaned.

## G15. Save As and review replacement

Press Ctrl+Shift+S with the staged rename. Choose Field notes (1).zip in the Windows picker. The target exists and verification found metadata that cannot be preserved.

![ArcForge Windows · G15 · Save As and review replacement](G15.png)

Identify the affected records before publication. Replace only the reviewed target, then open the saved copy with a fresh history. Cancellation, timeout or a changed target leaves both files and the staged edit intact. A retry starts a new review.

## G16. Revert to saved

Choose Revert to saved from File with one rename staged. This also resolves an interrupted edit in [G09](G.md#g09-direct-mode-interrupted).

![ArcForge Windows · G16 · Revert to saved](G16.png)

Cancel has initial focus and preserves history. Revert reloads the file from disk. Clear the edit and undo stack only once the reload succeeds. If the file changed or cannot be read, report the outcome without replacing the draft on failure.

## G17. Archive comment draft

Clear the selection in Field notes.zip, open Info and type in Archive comment.

![ArcForge Windows · G17 · Archive comment draft](G17.png)

Save below the editor stages one undoable change. Ctrl+S writes the archive, including an unstaged draft. Ctrl+Z edits text while the field has focus. Enforce the format’s UTF-8 byte limit. Show unknown encodings read-only. Cancel restores the prior comment.

## G18. Copy and paste in the same archive

Select Alpine lake.png, press Ctrl+C, select Illustrations and press Ctrl+V.

![ArcForge Windows · G18 · Copy and paste in the same archive](G18.png)

Select the new copy. Each paste is one undo step. Repeating Paste in this folder adds the next available suffix. Keep staged copies out of preview, extraction and listing exports until saved. If the clipboard changes or is busy, leave the document untouched and explain why.

## G19. Stage a deletion and restore it

Select Blue hour.png and press Delete with the archive list focused. Selection moves to the next surviving file.

![ArcForge Windows · G19 · Stage a deletion and restore it](G19.png)

Remove the entry from the working list. Recalculate folder totals. Deleting a folder includes hidden descendants in a single undo step. Undo restores the original position, selection and preview. The on-disk archive changes only after Save.

## G20. Create and name a folder

Select Illustrations and press Ctrl+Shift+N. ArcForge inserts the next free Windows folder name and opens the inline editor.

![ArcForge Windows · G20 · Create and name a folder](G20.png)

Enter applies a portable name. Escape keeps the generated name. Folder creation and renaming are two undo steps. Retain the typed value and focus on collisions. The folder accepts moves immediately and becomes an explicit empty folder on Save.

## G21. Direct Mode after a verified save

Turn on Direct Mode in [G08](G.md#g08-direct-mode-confirmation) and rename Alpine lake.png to Braies.png. The save completes successfully.

![ArcForge Windows · G21 · Direct Mode after a verified save](G21.png)

Clear the pending marker and retain the new row, expansion and scroll position. Keep Direct Mode visible in the status bar with Undo and Redo unavailable. Close or open another archive to end the mode. Route a failed save to [G09](G.md#g09-direct-mode-interrupted).

## G22. Read-only child archive

Open the encrypted entry Field notes.zip inside Delivery.zip and unlock the entry. Clear selection to inspect the inner archive.

![ArcForge Windows · G22 · Read-only child archive](G22.png)

Explain the read-only cause in Info. Keep Preview, Test, SHA-256, Extract and Export listing available. Disable editing and Direct Mode. Back at the root or the outer breadcrumb restores the exact entry and parent view. Forward reopens from a fresh copy.

## G23. Move entries within an archive

Drag Notes.txt over the collapsed Illustrations folder and hold for 700 ms. For the keyboard path use Ctrl+X, select the folder and press Ctrl+V.

![ArcForge Windows · G23 · Move entries within an archive](G23.png)

Outline the entire destination, expand on hover, and queue a valid release while children load. Ctrl held at release copies. Refuse collisions and moves into descendants before staging. Escape cancels the gesture. A successful move is one undo step.

## G24. Cut and paste between two archive windows

Cut Instructions.txt from Delivery.zip. In a separate window displaying Field notes.zip, select Documents and press Ctrl+V.

![ArcForge Windows · G24 · Cut and paste between two archive windows](G24.png)

Stage an independent copy in the target. Only after the target saves may the source stage removal of the exact written entries as one undo step. Saving the source completes the move. Failed, stale or cancelled transfers keep the originals. A paste into Explorer always copies.

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [F · Create an archive](F.md) · [H · Maintain, convert, protect and export](H.md) · [Icon credits](NOTICES.md)
