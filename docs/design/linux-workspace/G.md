# G · Edit, save and recover

[Linux gallery](README.md) · [Compare commands](Commands.md) · [Acceptance tests](Acceptance.md) · [Credits](NOTICES.md)

Proposed interaction states. Choose an ID to jump to a step. Each step includes the trigger, expected result and continuation.

- [G01–G05](#g01) · Add, sync, rename and undo
- [G06–G09](#g06) · Closing, source changes and Direct Mode
- [G10–G14](#g10) · External editors and nested archives
- [G15–G20](#g15) · Save As, revert and member operations
- [G21–G24](#g21) · Direct saves, read-only children and transfers
- [G25–G28](#g25) · Conflicts, editor lifetime and recovery
- [G29–G32](#g29) · Clipboard boundaries, stale transfers and editor storage

## G01

**Review files to add**

At the root, press Ctrl+D and select two files in the file chooser. Pasting local files from the file manager opens the same review.

![G01 · Review files to add](G01.png)

Choosing Stage changes adds both items in one undo step. Mark additions with a plus. Keep unavailable packed sizes blank until Save rechecks the originals. Cancel returns to the previous selection.

[Full resolution](G01.png) · [Chapter index](G.md)

## G02

**Synchronize a folder**

Select Illustrations and choose Archive › Update from Disk › Synchronize Folder. Compare the chosen folder with its target in the archive.

![G02 · Synchronize a folder](G02.png)

Page through all actions. Only the chosen subtree can lose records. Accepting this review stages one undoable edit. Preserve skipped items. Cancel leaves the draft unchanged.

[Full resolution](G02.png) · [Chapter index](G.md)

## G03

**Rename a member inline**

Select Alpine lake.png and press F2. The name stem is selected. Type Braies, keeping the extension.

![G03 · Rename a member inline](G03.png)

Enter stages the edit. Escape or a click elsewhere in the list discards the typed name on Linux. While composing text, accept the input method candidate first. An existing name leads to [G25](G.md#g25). Ctrl+Z operates on the text while the editor has focus.

[Full resolution](G03.png) · [Chapter index](G.md)

## G04

**Review only staged rows**

After [G03](G.md#g03), click the rename count or choose View › Only Staged Changes. Keep the newly sorted member selected.

![G04 · Review only staged rows](G04.png)

Show all restores expansion and scroll. Deleted rows contribute to the count only. Undoing the last change clears the filter in [G05](G.md#g05). Closing leads to [G06](G.md#g06).

[Full resolution](G04.png) · [Chapter index](G.md)

## G05

**Undo the last rename**

With focus in the archive list, press Ctrl+Z and then Alt+E to open Edit.

![G05 · Undo the last rename](G05.png)

The pending count and filter disappear. Ctrl+Shift+Z redoes the rename. A new edit replaces the redo branch. The text editor has its own history.

[Full resolution](G05.png) · [Chapter index](G.md)

## G06

**Close an edited document**

Click the close button, press Ctrl+W or request another document in the same window. Keep the pending change count visible.

![G06 · Close an edited document](G06.png)

Save must finish before the pending transition continues once. Choosing Discard drops only this document’s pending edits. Escape preserves selection and undo history. Cancelled or failed saves leave this window open. On Quit resolve each affected document separately.

[Full resolution](G06.png) · [Chapter index](G.md)

## G07

**Source changed on disk**

Press Ctrl+S after another app changed the archive. Keep the edit and refuse to overwrite the changed source.

![G07 · Source changed on disk](G07.png)

Reopen checks whether the staged edit still applies. If it cannot be restored, ask before discarding it. Cancel leaves this document and history intact.

[Full resolution](G07.png) · [Chapter index](G.md)

## G08

**Direct Mode confirmation**

Choose File › Direct Mode for an eligible document. Resolve any pending changes with Save, Discard or Cancel before enabling it.

![G08 · Direct Mode confirmation](G08.png)

Confirm to start verified saves after each future edit. Cancel keeps ordinary staging. The mode ends when this archive closes. Disable it for ineligible formats and nested archives.

[Full resolution](G08.png) · [Chapter index](G.md)

## G09

**Interrupted Direct Mode save**

After [G08](G.md#g08) rename the file, then stop the automatic write with File › Cancel Operation before publication.

![G09 · Interrupted Direct Mode save](G09.png)

Keep the edit staged. Save retries this version. Revert to Saved opens [G16](G.md#g16). A new edit retries both together. Turning off Direct Mode with a pending edit asks what to do first.

[Full resolution](G09.png) · [Chapter index](G.md)

## G10

**Accept a change from an external editor**

Open Blue hour.png in GIMP and save an edit there. Ask once two consecutive checks of the working copy agree.

![G10 · Accept a change from an external editor](G10.png)

Update rechecks the approved version and stages it against the original member, even after a pending move. Not now waits for another change. Stop watching leaves the temporary copy recoverable. Mask decrypted filenames.

[Full resolution](G10.png) · [Chapter index](G.md)

## G11

**Keep an external edit separately**

A change to the original archive prevents an editor update. Show why the original file cannot be replaced.

![G11 · Keep an external edit separately](G11.png)

Keep opens the Save dialog for a checked copy. Leave the editor file in place. After Save As, the watch still belongs to the old archive. Cancel the picker to retain the decision.

[Full resolution](G11.png) · [Chapter index](G.md)

## G12

**Save a nested ZIP**

Edit the complete Field notes.zip inside Delivery.zip and press Ctrl+S. Save As follows this same route. Choose a new file in the Save dialog.

![G12 · Save a nested ZIP](G12.png)

Verify the child copy and stage it on the precise parent entry in [G13](G.md#g13). A changed parent leaves that copy at the chosen path and reports where to find it. Cancel preserves the child and its edits.

[Full resolution](G12.png) · [Chapter index](G.md)

## G13

**Publish the outer archive separately**

[G12](G.md#g12) has verified Field notes.zip. Return to the exact member of Delivery.zip. Restore the parent selection, expansion and scroll.

![G13 · Publish the outer archive separately](G13.png)

Ctrl+S writes this level. Ctrl+Z removes only the pending replacement. The separate child copy stays in Projects. Repeat once per enclosing archive. A pending Close stops here for the parent decision.

[Full resolution](G13.png) · [Chapter index](G.md)

## G14

**Recover an interrupted editor session**

Launch after an interrupted session. List ordinary changed files by name, and show decrypted files only as counts under the source archive.

![G14 · Recover an interrupted editor session](G14.png)

Recover moves the offered copies to a chosen folder without replacing existing files. Discard deletes only these copies. Cancel asks again at the next launch. Never touch live sessions.

[Full resolution](G14.png) · [Chapter index](G.md)

## G15

**Review a replacement before Save As**

Press Ctrl+Shift+S and choose an existing Field notes copy.zip in the Save dialog. Review the verified target and any metadata that could not be preserved.

![G15 · Review a replacement before Save As](G15.png)

Replace only the reviewed target and open the copy with a fresh history. Cancel, timeout or target changes leave the files and edit intact. A retry builds a fresh plan.

[Full resolution](G15.png) · [Chapter index](G.md)

## G16

**Revert to the last saved archive**

Choose File › Revert to Saved while a rename is pending. This also resolves an interrupted edit in [G09](G.md#g09).

![G16 · Revert to the last saved archive](G16.png)

Cancel keeps every edit. Revert must reload successfully before the undo history can be cleared. If the file cannot be read, keep the current document intact.

[Full resolution](G16.png) · [Chapter index](G.md)

## G17

**Edit the archive comment**

Deselect all with Edit › Select None, then start typing in the comment field. Mark the document as changed immediately.

![G17 · Edit the archive comment](G17.png)

Save below the editor stages one change. Ctrl+S also includes an unstaged draft. Ctrl+Z in the field edits text. Cancel restores the prior comment. Count encoded bytes and keep undecodable legacy comments read-only.

[Full resolution](G17.png) · [Chapter index](G.md)

## G18

**Copy into the same folder**

Copy Alpine lake.png with Ctrl+C, select Illustrations, then press Ctrl+V. Use the next available Linux copy name.

![G18 · Copy into the same folder](G18.png)

Each paste adds one undo step. The next copy becomes Alpine lake (copy 2).png. A staged copy has no independent bytes to preview, extract or export. Check clipboard ownership before acting.

[Full resolution](G18.png) · [Chapter index](G.md)

## G19

**Delete and restore a member**

Select Blue hour.png and press Delete outside a text field. Move focus to First light.png.

![G19 · Delete and restore a member](G19.png)

Recalculate totals and the deletion count. Deleting a folder includes hidden descendants in one undo step. Ctrl+Z restores the original position, selection and preview. The archive on disk changes only after Save.

[Full resolution](G19.png) · [Chapter index](G.md)

## G20

**Create and name a folder**

Select Illustrations and press Ctrl+Shift+N. Use Untitled Folder, numbered if necessary, with its editor active.

![G20 · Create and name a folder](G20.png)

Enter applies the name. Escape keeps the generated name. Folder creation and renaming are two undo steps. Retain the text on collision. A new folder accepts moves immediately.

[Full resolution](G20.png) · [Chapter index](G.md)

## G21

**Direct Mode after a successful write**

Enable Direct Mode as in [G08](G.md#g08). Rename Alpine lake.png to Braies.png and wait for verification and publication. Press [F10](F.md#f10) to inspect File.

![G21 · Direct Mode after a successful write](G21.png)

Keep the renamed member selected at its new position. Preserve the checked menu item and status message until the archive closes. Undo and Redo stay unavailable. [G09](G.md#g09) covers interruption.

[Full resolution](G21.png) · [Chapter index](G.md)

## G22

**Inspect a read-only child**

Open and unlock an encrypted Field notes.zip entry in Delivery.zip. Deselect all in the child.

![G22 · Inspect a read-only child](G22.png)

Keep Preview, Test, SHA-256, Extract and Export Listing. Disable edits and Direct Mode. Back at the root or the outer breadcrumb restores the exact record. Forward reads a fresh copy.

[Full resolution](G22.png) · [Chapter index](G.md)

## G23

**Move within the outline**

Drag Notes.txt over the collapsed Illustrations folder. Hold for 700 ms to spring it open. For keyboard access, use Ctrl+X and Ctrl+V.

![G23 · Move within the outline](G23.png)

Outline the entire target. A release while children load must wait for validation. Hold Ctrl at release to make a copy. Escape cancels. Prevent moves into descendants or existing records. [H19](H.md#h19) shows a collision.

[Full resolution](G23.png) · [Chapter index](G.md)

## G24

**Transfer between two windows**

Cut Instructions.txt from Delivery.zip. In Field notes.zip, select Documents and paste with Ctrl+V.

![G24 · Transfer between two windows](G24.png)

Stage an independent copy. Save Field notes.zip first. Only the exact entries committed may then be staged for deletion in Delivery.zip, as one undoable edit. Save the source to finish. A stale transfer or failed save keeps the originals. Pasting in a file manager always copies.

[Full resolution](G24.png) · [Chapter index](G.md)

## G25

**Recover a duplicate name**

Try renaming Alpine lake.png to Blue hour.png in [G03](G.md#g03). Reopen the inline editor on the original member with the failed name intact.

![G25 · Recover a duplicate name](G25.png)

Focus the invalid name. Enter retries after correction. Escape brings back the old name without an undo entry. A folder rename also checks descendants hidden by search.

[Full resolution](G25.png) · [Chapter index](G.md)

## G26

**Resolve editor changes before closing**

Close the document after choosing Not now for a changed working copy in [G10](G.md#g10). Ask again before losing the edit.

![G26 · Resolve editor changes before closing](G26.png)

Update in archive keeps the window open and stages the checked edit for Save. Don’t update continues without this change. Cancel leaves it watched. Resolve other changed copies individually.

[Full resolution](G26.png) · [Chapter index](G.md)

## G27

**Opt in to confirmed editor saves**

Press Shift+[F10](F.md#f10) on a text file open in an editor configured to confirm completed saves.

![G27 · Opt in to confirmed editor saves](G27.png)

The choice applies only to this working copy. Accept only the version confirmed by the editor. Stage that version and require Save to write the archive. Disable the option to restore the normal [G10](G.md#g10) question. Escape returns focus to Notes.txt.

[Full resolution](G27.png) · [Chapter index](G.md)

## G28

**Recover an unpublished verified archive**

ArcForge restarts after verification completed but before the new archive received its destination name.

![G28 · Recover an unpublished verified archive](G28.png)

Recover moves the checked file or set to a user-selected folder under free names. It never replaces the source automatically. Discard only the offered stage. Cancel defers the decision.

[Full resolution](G28.png) · [Chapter index](G.md)

## G29

**Copy between ArcForge windows without Xwayland**

Copy a saved member with Ctrl+C in a Wayland session without an X server. Text still works. This build cannot offer a file list to other applications in this session.

![G29 · Copy between ArcForge windows without Xwayland](G29.png)

Paste into another ArcForge window still works through the matching text. To hand a real file to another program, choose Extract Selected. If the clipboard changes while ArcForge prepares a file list, never replace the new clipboard contents.

[Full resolution](G29.png) · [Chapter index](G.md)

## G30

**Retain the source after a stale Cut**

Follow [G24](G.md#g24), then stage another change in Delivery.zip before saving the destination. Field notes.zip now contains the verified copy.

![G30 · Retain the source after a stale Cut](G30.png)

Do not remove the changed source or silently queue its deletion. Keep pending edits. Explain that both archives still contain the file. Let the user review and remove it manually if appropriate.

[Full resolution](G30.png) · [Chapter index](G.md)

## G31

**Protect free space when opening an external editor**

Open a 3.3 MiB archive member in an external editor. The 8 GiB temporary volume has 257 MiB left. The copy would breach the 256 MiB reserve.

![G31 · Protect free space when opening an external editor](G31.png)

Keep the archive open. Do not write a working copy or launch the editor. Offer extraction to another volume and recheck its free space. A bounded in-app preview stays available.

[Full resolution](G31.png) · [Chapter index](G.md)

## G32

**Recover an editor change after the archive closes**

Drag an ordinary image to another application. Close Field notes.zip while the editor is still using its working copy. Save a change in the editor.

![G32 · Recover an editor change after the archive closes](G32.png)

Update rechecks the original archive before reopening and staging the approved file. A missing, moved or replaced archive offers Keep as in [G11](G.md#g11). Closing the editor never commits an archive rewrite. An ordinary Open With copy has a different lifetime.

[Full resolution](G32.png) · [Chapter index](G.md)

---

[F · Create archives](F.md) · [H · Tools, formats and files on disk](H.md) · [All chapters](README.md)
