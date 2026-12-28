# H · Tools, formats and files on disk

[Linux gallery](README.md) · [Compare commands](Commands.md) · [Acceptance tests](Acceptance.md) · [Credits](NOTICES.md)

Proposed interaction states. Choose an ID to jump to a step. Each step includes the trigger, expected result and continuation.

- [H01–H06](#h01) · Test, repair, rebuild, convert and clean
- [H07–H10](#h07) · Encoding, limits and AppleDouble
- [H11–H15](#h11) · Encryption, listing export and mail
- [H16–H21](#h16) · Archive file operations, updates and credentials
- [H22–H27](#h22) · Damage, resource forks and incomplete output
- [H28–H30](#h28) · Unavailable keyring, Trash and locked store

## H01

**Complete a test on Linux**

Press Ctrl+T with one file selected. Read the entire saved archive, including hidden records, without writing any output.

![H01 · Complete a test on Linux](H01.png)

After success keep the list focused and show the result in the status bar. Ctrl+J opens Activity. Escape while testing requests a stop and must report actual coverage. A subsequent edit or source change invalidates this result.

[Full resolution](H01.png) · [Chapter index](H.md)

## H02

**Report a damaged entry**

Test a copy with one damaged image and expand Details. Distinguish damage from an unreadable source, unsupported entry or an incomplete test.

![H02 · Report a damaged entry](H02.png)

Choose Select damaged entries to reveal the affected items in [H22](H.md#h22). Enter, Escape and Close all dismiss the report. Offer repair only with suitable recovery data.

[Full resolution](H02.png) · [Chapter index](H.md)

## H03

**Repair a RAR copy**

Choose Archive › Repair Archive for Survey.rar, whose main header declares a recovery record. Choose a new file in the Save dialog.

![H03 · Repair a RAR copy](H03.png)

Repair only a new copy. The verification pass must find no remaining repair work. If the record is missing or the damage exceeds its coverage, explain why. Cancel preserves the original.

[Full resolution](H03.png) · [Chapter index](H.md)

## H04

**Rebuild missing RAR volumes**

Open the first part of a set with a missing second volume. Choose Rebuild Volumes when a usable recovery volume is available.

![H04 · Rebuild missing RAR volumes](H04.png)

Verify each rebuilt part before placing it in the set. Keep missing names. A damaged part needs a separate folder. Disable Rebuild for insufficient recovery data. Stop or Cancel removes unpublished output.

[Full resolution](H04.png) · [Chapter index](H.md)

## H05

**Convert to a new format**

Choose Archive › Convert Archive, select 7z and review the proposed output. Resolve ambiguous names before proceeding.

![H05 · Convert to a new format](H05.png)

Require approval for each disclosed loss. Convert stays unavailable until then. Check the new file before publication. Stop discards temporary output. Keep the ZIP unchanged.

[Full resolution](H05.png) · [Chapter index](H.md)

## H06

**Review portable cleanup**

Choose Archive › Portable Cleanup in a ZIP containing Finder metadata. Check each record before proposing its removal.

![H06 · Review portable cleanup](H06.png)

Stage all approved removals in a single undo step. Preserve unpaired, ambiguous, malformed and oversized records. Recheck approved data before Save. If the source changed, ask for a new review.

[Full resolution](H06.png) · [Chapter index](H.md)

## H07

**Read a legacy filename**

Choose Archive › Filename Encoding. Select a scope and compare name bytes against both ZIP headers. Raw recovery is a separate choice.

![H07 · Read a legacy filename](H07.png)

Enter applies the verified interpretation and refreshes the same item IDs. No bytes change. Reset proposes Automatic for the chosen scope. Escape leaves this reading intact. Use [H08](H.md#h08) for a write or [H24](H.md#h24) if evidence conflicts.

[Full resolution](H07.png) · [Chapter index](H.md)

## H08

**Stage UTF-8 names and comments**

Choose Archive › Convert Filenames to UTF-8 after [H07](H.md#h07). Choose a separate encoding for legacy comments. Compare flags, original bytes and extra fields.

![H08 · Stage UTF-8 names and comments](H08.png)

Stage conversion is one undoable operation. Block unresolved conflicts or collisions. Save writes both headers. Resetting the display policy must retain the staged conversion.

[Full resolution](H08.png) · [Chapter index](H.md)

## H09

**Set ZIP write limits**

Choose ZIP Write Limits in Archive or in Advanced on the Compression page of New Archive. Show the active profile.

![H09 · Set ZIP write limits](H09.png)

Remember an explicit change for subsequent writes. Recalculate affected drafts. Cancel retains the current profile. A limit reached during Save leaves the source and staged edits intact.

[Full resolution](H09.png) · [Chapter index](H.md)

## H10

**Choose what to do with macOS metadata**

Choose Archive › macOS Metadata in Archives. Leave out is the Linux default for verified metadata companions.

![H10 · Choose what to do with macOS metadata](H10.png)

An ordinary file with a similar name remains a file. Keep writes exact sidecar bytes and includes them in conflict review. Ask defers this decision to the next extraction. The Linux app never offers to apply resource forks.

[Full resolution](H10.png) · [Chapter index](H.md)

## H11

**Choose an encryption change**

Open Archive › Set Password for an encrypted ZIP. Show the two possible changes to this archive.

![H11 · Choose an encryption change](H11.png)

Change password opens [H12](H.md#h12). Remove password opens [H13](H.md#h13). Cancel leaves protection untouched. Ask for the current password if needed. [H21](H.md#h21) only affects the keyring.

[Full resolution](H11.png) · [Chapter index](H.md)

## H12

**Set or change a ZIP password**

Choose Change password in [H11](H.md#h11). For an unprotected ZIP, Set Password opens the entry dialog directly.

![H12 · Set or change a ZIP password](H12.png)

Stage the edit only when both values match. Save reads protected files using the old password and verifies the new archive using the new one. Failure preserves the original and the draft. Undo restores the previous choice.

[Full resolution](H12.png) · [Chapter index](H.md)

## H13

**Remove protection on save**

Choose Remove password in [H11](H.md#h11). Identify the affected archive and what a future reader could open.

![H13 · Remove protection on save](H13.png)

Undo remains available until Save writes and verifies the unencrypted result. Cancel keeps encryption. Forgetting the keyring entry never removes file protection.

[Full resolution](H13.png) · [Chapter index](H.md)

## H14

**Export a listing by scope**

Open Archive › Export Listing. Full Archive uses retained records in archive order. Current View preserves the visible display order. Selection includes each member and all selected folder descendants once.

![H14 · Export a listing by scope](H14.png)

Choose CSV or Text to open the Save dialog with a proposed filename. Use a new destination. Include staged names and the scope and entry IDs. Omit staged deletions. Escape backs out one level.

[Full resolution](H14.png) · [Chapter index](H.md)

## H15

**Export mail as EML**

Select Inbox in Field mail.pst. Choose Archive › Export as EML and a local destination using the desktop folder chooser. A single message uses the Save dialog.

![H15 · Export mail as EML](H15.png)

Preserve folder hierarchy and generate available names. Stop keeps completed output and removes the current partial message. [H27](H.md#h27) covers a missing attachment. Never replace the Outlook source.

[Full resolution](H15.png) · [Chapter index](H.md)

## H16

**Move the archive on disk**

Open File › Move Archive To. This acts on Field notes.zip itself, regardless of the selected member.

![H16 · Move the archive on disk](H16.png)

Pick a location, open Other Folder or use Edit Places. Check pending edits first as in [G06](G.md#g06). If the user chooses Discard, retain the draft until the move succeeds. [H18](H.md#h18) covers Trash and [H26](H.md#h26) covers a cross-volume warning.

[Full resolution](H16.png) · [Chapter index](H.md)

## H17

**Rename the archive itself**

Choose File › Rename Archive for Field notes.zip. The Save dialog starts in Downloads with the current name. Enter a new basename including the extension.

![H17 · Rename the archive itself](H17.png)

Review any existing destination before replacement. On success update the path in the current window and in recent archives. Escape preserves the old path. To rename a member instead, press F2 as in [G03](G.md#g03).

[Full resolution](H17.png) · [Chapter index](H.md)

## H18

**Restore an archive from Trash**

Choose Move to Trash in [H16](H.md#h16) for a saved archive. Use gio trash with the freedesktop Trash rules. Close the document and remove the recent path only after the operation succeeds. Open Trash in the file manager and right-click the archive.

![H18 · Restore an archive from Trash](H18.png)

Restore the archive at its original path from the file manager. Opening it again follows normal document handling. If Trash is unavailable, show [H29](H.md#h29). Never silently delete the original.

[Full resolution](H18.png) · [Chapter index](H.md)

## H19

**Refuse a conflicting move**

Drag Alpine lake.png and Blue hour.png onto Photos as in [G23](G.md#g23). One destination name is occupied. Refuse the entire move before staging.

![H19 · Refuse a conflicting move](H19.png)

Dismiss the alert to restore both selected source records. Rename a file or choose another folder to retry. Keep the existing destination and undo history intact.

[Full resolution](H19.png) · [Chapter index](H.md)

## H20

**Update and freshen from disk**

Choose Archive › Update from Disk. Update adds new files and replaces older copies. Freshen only refreshes existing files. Folder variants include the folder name.

![H20 · Update and freshen from disk](H20.png)

A file or folder picker feeds the same preflight as [G01](G.md#g01). Synchronize Folder compares one directory against the archive scope and opens [G02](G.md#g02). Its deletion review is explicit. No disk change during review.

[Full resolution](H20.png) · [Chapter index](H.md)

## H21

**Forget one stored password**

On a desktop with a Secret Service, open the Archive menu for a document with a remembered password. Choose Forget Remembered Password.

![H21 · Forget one stored password](H21.png)

Delete just this document’s stored item. The current window retains its session password until closed. Leave the file encrypted. Opening it again requires a password. Forget All Remembered Passwords asks for separate confirmation.

[Full resolution](H21.png) · [Chapter index](H.md)

## H22

**Find the damaged member**

Choose Select Damaged Entries in [H02](H.md#h02). Expand its ancestors, select the exact record and display the test result in the Inspector.

![H22 · Find the damaged member](H22.png)

Replace any earlier verified indicator with the failure. Keep the affected record selected when the alert closes. Invalidate this test result on reload, save, edit or source change.

[Full resolution](H22.png) · [Chapter index](H.md)

## H23

**Inspect a Mac resource fork**

Open a MacBinary envelope with a data fork and a verified AppleDouble companion. Select the data fork. Reveal metadata without treating the companion as a second document.

![H23 · Inspect a Mac resource fork](H23.png)

Choose Keep as ._ files in [H10](H.md#h10) to preserve the resource fork as a separate file. Otherwise Linux omits verified companions by default. A separately opened AppleDouble record must never manufacture an empty data file.

[Full resolution](H23.png) · [Chapter index](H.md)

## H24

**Resolve conflicting name evidence**

Open Filename Encoding on a ZIP where the local header and central directory disagree. Require an explicit header-qualified candidate for entry 7.

![H24 · Resolve conflicting name evidence](H24.png)

Apply becomes available only after choosing a valid candidate and checking the resulting paths. Keep other records unchanged. Cancel restores the old interpretation. Any subsequent write follows the separate conversion review in [H08](H.md#h08).

[Full resolution](H24.png) · [Chapter index](H.md)

## H25

**Replace a rejected remembered password**

The first keyring attempt failed. Remove the rejected stored value and reopen the secure password prompt with the opt-in still checked.

![H25 · Replace a rejected remembered password](H25.png)

Retry the user-entered value without asking the keyring again. Replace the saved value only after verification. Clearing the checkbox opts out. Cancel restores the previous document without retaining the rejected value.

[Full resolution](H25.png) · [Chapter index](H.md)

## H26

**Move across file systems with a retained original**

Move Field notes.zip from Downloads to a connected drive. The copy has been checked and published, but the original could not be removed.

![H26 · Move across file systems with a retained original](H26.png)

Open the verified destination and update the recent path. Identify both locations. A stop before publication removes the stage and keeps the original. After publication report what remains in both places.

[Full resolution](H26.png) · [Chapter index](H.md)

## H27

**Report an incomplete message attachment**

[H15](H.md#h15) finished rebuilding all ten messages. One attachment could not be read. Distinguish the message count from the missing part.

![H27 · Report an incomplete message attachment](H27.png)

Identify the message and the omitted attachment. Include the omission in that exported message only. Leave published messages available. Report any stopped export separately.

[Full resolution](H27.png) · [Chapter index](H.md)

## H28

**Unlock without a Secret Service**

Open a protected archive in a desktop session with no usable Secret Service. The available system prompt can accept a password.

![H28 · Unlock without a Secret Service](H28.png)

Omit the remember option and the conditional Forget commands. Use the verified value until this document closes. Keep credentials out of configuration, history, status and process arguments. No user has to install a keyring to continue.

[Full resolution](H28.png) · [Chapter index](H.md)

## H29

**Keep the archive when Trash is unavailable**

Choose File › Move Archive To › Move to Trash on a mounted drive that does not provide a usable Trash location.

![H29 · Keep the archive when Trash is unavailable](H29.png)

If the desktop trash operation fails, keep the document open, preserve the original path and offer another folder. Never substitute permanent deletion. Returning from the chooser without selecting a folder leaves the document intact.

[Full resolution](H29.png) · [Chapter index](H.md)

## H30

**Handle a locked keyring without blocking work**

Decline the request to unlock a desktop keyring. Ask for the archive password in the app’s system prompt.

![H30 · Handle a locked keyring without blocking work](H30.png)

A reachable but locked store still permits opt-in. If the archive accepts the password and the store cannot save it, keep the archive open with session access and report the unsaved credential. A missing service uses [H28](H.md#h28). A rejected saved value uses [H25](H.md#h25).

[Full resolution](H30.png) · [Chapter index](H.md)

---

[G · Edit, save and recover](G.md) · [I · File managers, mounts and transfers](I.md) · [All chapters](README.md)
