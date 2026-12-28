# H · Tools, format decisions and file operations

[macOS gallery](README.md)  ·  [Commands](Commands.md)  ·  [Image credits](NOTICES.md)

These are proposed macOS states. Choose an ID to jump to a step. Each step describes the trigger, the visible result and the expected continuation.

- **[H01–H06](#h01)** · Test, repair, rebuild, convert and clean
- **[H07–H10](#h07)** · Encoding, limits and Mac metadata
- **[H11–H15](#h11)** · Encryption, listing export and mail
- **[H16–H21](#h16)** · Archive file operations, updates and Keychain
- **[H22–H27](#h22)** · Damaged entries, resource forks and incomplete output

## H01

**Complete a test on macOS**

Press Command-T with one file selected. Read the entire saved archive, including hidden records, without writing any output.

![H01 · Complete a test on macOS](H01.png)

After success show a native completion report. Return or OK closes it. Command-Period while testing requests a stop and must report actual coverage. A subsequent edit or source change invalidates this result.

[Full resolution](H01.png) · [Chapter index](H.md)

## H02

**Report a damaged entry**

Test a copy with one damaged image. Distinguish damage from an unreadable source, unsupported entry or an incomplete test.

![H02 · Report a damaged entry](H02.png)

Select Damaged Entries reveals the affected items in [H22](H.md#h22). Return accepts OK. An AppKit alert without Cancel does not bind Escape. Offer Repair only with suitable recovery data.

[Full resolution](H02.png) · [Chapter index](H.md)

## H03

**Repair a RAR copy**

Choose Archive › Repair Archive for Survey.rar, whose main header declares a recovery record. Choose a new file in the Save panel.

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

Stage Removals creates one undoable edit. Preserve unpaired, ambiguous, malformed and oversized records. Recheck approved data before Save. If the source changed, ask for a new review.

[Full resolution](H06.png) · [Chapter index](H.md)

## H07

**Read a legacy filename**

Press Shift-Command-E. Select a scope and compare name bytes against both ZIP headers. Raw recovery is a separate choice.

![H07 · Read a legacy filename](H07.png)

Return applies the verified interpretation and refreshes the same item IDs. No bytes change. Reset proposes Automatic for the chosen scope. Escape leaves this reading intact. Use [H08](H.md#h08) for a write or [H24](H.md#h24) if evidence conflicts.

[Full resolution](H07.png) · [Chapter index](H.md)

## H08

**Stage UTF-8 names and comments**

Choose Archive › Convert Filenames to UTF-8 after [H07](H.md#h07). Choose a separate encoding for legacy comments. Compare flags, original bytes and extra fields.

![H08 · Stage UTF-8 names and comments](H08.png)

Stage Conversion is one undoable operation. Block unresolved conflicts or collisions. Save writes both headers. Resetting the display policy must retain the staged conversion.

[Full resolution](H08.png) · [Chapter index](H.md)

## H09

**Set ZIP write limits**

Choose ZIP Write Limits in Archive or in Advanced on the Compression page of New Archive. Show the active profile.

![H09 · Set ZIP write limits](H09.png)

Remember an explicit change for subsequent writes. Recalculate affected drafts. Cancel retains the current profile. A limit reached during Save leaves the source and staged edits intact.

[Full resolution](H09.png) · [Chapter index](H.md)

## H10

**Apply macOS metadata to files**

Choose Archive › macOS Metadata in Archives. Apply to Files is the Mac default for verified metadata companions.

![H10 · Apply macOS metadata to files](H10.png)

Apply restores eligible resource forks, Finder information and extended attributes. Keep as ._ Files preserves raw sidecars. Leave Out omits verified companions. Ask defers the choice to each extraction. Ordinary lookalikes stay ordinary files.

[Full resolution](H10.png) · [Chapter index](H.md)

## H11

**Choose an encryption change**

Open Archive › Set Password for an encrypted ZIP. Show the two possible changes to this archive.

![H11 · Choose an encryption change](H11.png)

Change Password opens [H12](H.md#h12). Remove Password opens [H13](H.md#h13). Cancel leaves protection untouched. Ask for the current password if needed. Forget Remembered Password is a separate Keychain action in [H21](H.md#h21).

[Full resolution](H11.png) · [Chapter index](H.md)

## H12

**Set or change a ZIP password**

Choose Change Password in [H11](H.md#h11). For an unprotected ZIP, Set Password opens the entry sheet directly.

![H12 · Set or change a ZIP password](H12.png)

Stage the edit only when both values match. Save reads protected files using the old password and verifies the new archive using the new one. Failure preserves the original and the draft. Undo restores the previous choice.

[Full resolution](H12.png) · [Chapter index](H.md)

## H13

**Remove protection on save**

Choose Remove Password in [H11](H.md#h11). Identify the affected archive and what a future reader could open.

![H13 · Remove protection on save](H13.png)

Stage Removal is undoable until Save writes and verifies the unencrypted result. Cancel keeps encryption. Forgetting the Keychain entry never removes file protection.

[Full resolution](H13.png) · [Chapter index](H.md)

## H14

**Export a listing by scope**

Open Archive › Export Listing. Full Archive uses retained records in archive order. Current View preserves the visible display order. Selection includes each member and all selected folder descendants once.

![H14 · Export a listing by scope](H14.png)

Choose CSV or Text to open the Save panel with a proposed filename. Use a new destination. Include staged names and the scope and entry IDs. Omit staged deletions. Escape backs out one level.

[Full resolution](H14.png) · [Chapter index](H.md)

## H15

**Export mail as EML**

In Ultimate, select Inbox in Field mail.pst. Choose Archive › Export as EML and a destination. A single message uses the Save panel.

![H15 · Export mail as EML](H15.png)

For multiple messages preserve folder hierarchy and generate available names. Stop keeps completed output and removes the current partial message. [H27](H.md#h27) covers a missing attachment. Never replace the Outlook source.

[Full resolution](H15.png) · [Chapter index](H.md)

## H16

**Move the archive on disk**

Open the toolbar Move menu. The main button and File › Move To open the folder panel. Operate on Field notes.zip itself, regardless of the selected member.

![H16 · Move the archive on disk](H16.png)

Pick a location, open Other Folder or use Edit Places. Check pending edits first as in [G06](G.md#g06). If the user chooses Don’t Save, retain the draft until the move succeeds. [H18](H.md#h18) covers Trash and [H26](H.md#h26) covers a cross-volume warning.

[Full resolution](H16.png) · [Chapter index](H.md)

## H17

**Rename the archive itself**

Choose File › Rename for Field notes.zip. The save panel starts in Downloads with the current name. Enter a new basename including the extension.

![H17 · Rename the archive itself](H17.png)

Review any existing destination before replacement. On success update the represented URL and Open Recent. Escape preserves the old path. To rename a member instead, press Return as in [G03](G.md#g03).

[Full resolution](H17.png) · [Chapter index](H.md)

## H18

**Return an archive from the Trash**

Choose Move to Trash in [H16](H.md#h16) for a saved archive. Close the document and remove the recent path only after the system succeeds. In Finder, open Trash and Control-click the archive.

![H18 · Return an archive from the Trash](H18.png)

Finder’s Put Back restores the archive at its original path. Opening it again follows normal document handling. If Trash is unavailable, report the error and keep the original file. Never silently delete it.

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

**Forget a single Keychain entry**

Open Archive for a document with a remembered password. Choose Forget Remembered Password.

![H21 · Forget a single Keychain entry](H21.png)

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

Apply to Files in [H10](H.md#h10) restores the resource fork and Finder information when eligible. Keep the companion instead if requested. A separately opened AppleDouble record must never manufacture an empty data file.

[Full resolution](H23.png) · [Chapter index](H.md)

## H24

**Resolve conflicting name evidence**

Open Filename Encoding on a ZIP where the local header and central directory disagree. Require an explicit header-qualified candidate for entry 7.

![H24 · Resolve conflicting name evidence](H24.png)

Apply becomes available only after choosing a valid candidate and checking the resulting paths. Keep other records unchanged. Cancel restores the old interpretation. Any subsequent write follows the separate conversion review in [H08](H.md#h08).

[Full resolution](H24.png) · [Chapter index](H.md)

## H25

**Replace a rejected remembered password**

The first Keychain attempt failed. Remove the rejected stored value and reopen the secure password prompt with the opt-in still checked.

![H25 · Replace a rejected remembered password](H25.png)

Retry the user-entered value without asking Keychain again. Replace the saved value only after verification. Clearing the checkbox opts out. Cancel restores the previous document without retaining the rejected value.

[Full resolution](H25.png) · [Chapter index](H.md)

## H26

**Move across volumes with a retained original**

Move Field notes.zip from Downloads to a connected drive. The copy has been checked and published, but macOS could not remove the original.

![H26 · Move across volumes with a retained original](H26.png)

Open the verified destination and update Open Recent. Identify both locations. A stop before publication removes the stage and keeps the original. Once published, never report that the archive has disappeared.

[Full resolution](H26.png) · [Chapter index](H.md)

## H27

**Report an incomplete message attachment**

[H15](H.md#h15) finished rebuilding all ten messages. One attachment could not be read. Distinguish the message count from the missing part.

![H27 · Report an incomplete message attachment](H27.png)

Identify the message and the omitted attachment. Include the omission in that exported message only. Leave published messages available. Report any stopped export separately.

[Full resolution](H27.png) · [Chapter index](H.md)

---

[G · Edit and save](G.md)  ·  [I · Finder, Quick Look extension and automation](I.md)  ·  [All chapters](README.md)
