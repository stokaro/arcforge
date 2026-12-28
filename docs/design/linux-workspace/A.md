# A · Open, collect and recover

[Linux gallery](README.md) · [Compare commands](Commands.md) · [Acceptance tests](Acceptance.md) · [Credits](NOTICES.md)

> [A19](A.md#a19) is the resource-exhaustion review from [#1167](https://github.com/stokaro/arcforge/issues/1167). The file manager and system panel illustrations are examples. Use the actual host picker and credential helpers.

Proposed interaction states. Choose an ID to jump to a step. Each step includes the trigger, expected result and continuation.

- [A01–A04](#a01) · Empty window, Drop Bar and collection
- [A05–A09](#a05) · Choose, drop and unlock
- [A10–A13](#a10) · Missing, partial and ambiguous input
- [A14–A17](#a14) · Relocate, authorize or recover
- [A18–A20](#a18) · Paths, resource limits and recent archives

## A01

**An empty document**

Launch ArcForge without an archive or press Ctrl+Alt+N.

![A01 · An empty document](A01.png)

Open Archive opens [A05](A.md#a05). New Archive opens [F01](F.md#f01). A recent archive starts [A06](A.md#a06). Keep both actions reachable when the Drop Bar is unavailable.

[Full resolution](A01.png) · [Chapter index](A.md)

## A02

**Target the Drop Bar**

Drag three archives over Test in a window with presets.

![A02 · Target the Drop Bar](A02.png)

Dropping queues one test per unique archive. Leaving the tile restores the normal drop zone. A creation preset opens [F01](F.md#f01) with its inputs. An extraction preset accepts one archive.

[Full resolution](A02.png) · [Chapter index](A.md)

## A03

**One report for a batch**

Wait for the last operation from [A02](A.md#a02).

![A03 · One report for a batch](A03.png)

OK dismisses the result. Ctrl+J brings Activity forward. Nothing was extracted or written by Test.

[Full resolution](A03.png) · [Chapter index](A.md)

## A04

**Collect copied files from the file manager**

Enable File › Collect Copied Files in an empty window. Copy files from two locations in the file manager.

![A04 · Collect copied files from the file manager](A04.png)

Read only new file lists during this session. Delete removes rows only. Create Archive starts a draft. Cancelling it keeps the collection. Stop Collecting clears the list and ends collection.

[Full resolution](A04.png) · [Chapter index](A.md)

## A05

**System Open panel**

Choose Open Archive, File › Open Archive or Ctrl+O.

![A05 · System Open panel](A05.png)

Use the desktop FileChooser portal. A transport failure can use the supported GTK helper. A cancellation is final. Open proceeds to [A06](A.md#a06). Cancel restores the original window and selection.

[Full resolution](A05.png) · [Chapter index](A.md)

## A06

**Open in progress**

Open a supported source from the file manager, a launcher, Recents or the panel.

![A06 · Open in progress](A06.png)

A quick read skips the intermediate state. Cancel or File › Cancel Operation returns to the previous document. Suppress stale replies. An encrypted directory requires [A08](A.md#a08). Success leads to [B01](B.md#b01).

[Full resolution](A06.png) · [Chapter index](A.md)

## A07

**Drop an archive into an editable one**

Drop Postcards.7z on Field notes.zip.

![A07 · Drop an archive into an editable one](A07.png)

Open checks for unsaved work before switching documents. Add opens [G01](G.md#g01) with the entire archive as one input. Cancel does neither. Ordinary files use the add review directly.

[Full resolution](A07.png) · [Chapter index](A.md)

## A08

**Unlock encrypted names**

The directory in Private.7z is encrypted.

![A08 · Unlock encrypted names](A08.png)

Unlock retries only this source. Saving to the keyring is opt-in and requires a working Secret Service. Use the supported GTK or Qt credential helper. The archive stays out of Recents. A wrong password leads to [A09](A.md#a09).

[Full resolution](A08.png) · [Chapter index](A.md)

## A09

**Retry without remembering an invalid password**

The provider rejects the password from [A08](A.md#a08).

![A09 · Retry without remembering an invalid password](A09.png)

Clear and refocus the field. A correct retry resumes the same open. Cancel returns to the previous archive. Never remember a rejected value.

[Full resolution](A09.png) · [Chapter index](A.md)

## A10

**Locate a missing volume**

Open Survey.part1.rar without its second volume.

![A10 · Locate a missing volume](A10.png)

Choose File validates membership of the replacement. Rebuild is a separate capability in [H04](H.md#h04). Cancel preserves the previous document.

[Full resolution](A10.png) · [Chapter index](A.md)

## A11

**Incomplete ZIP download**

Open a ZIP without its end record.

![A11 · Incomplete ZIP download](A11.png)

Scan for Entries opens [A17](A.md#a17) when recovery succeeds. Show in Folder reveals the original so the user can check the transfer. No repair is performed.

[Full resolution](A11.png) · [Chapter index](A.md)

## A12

**Choose an interpretation**

Open a PNG containing a second supported representation.

![A12 · Choose an interpretation](A12.png)

Open as ZIP lists entries. Open Image hands the file to the associated app only on request. Cancel leaves the source untouched. File › Open As can choose a reader explicitly.

[Full resolution](A12.png) · [Chapter index](A.md)

## A13

**Resolve a dependent image**

Open a WIM with files supplied by a base image.

![A13 · Resolve a dependent image](A13.png)

Use the system panel to select the matching base. Later keeps available entries visible. Retain the unresolved state in the Inspector and offer another attempt.

[Full resolution](A13.png) · [Chapter index](A.md)

## A14

**Locate a moved recent archive**

Select a path from an unavailable external volume.

![A14 · Locate a moved recent archive](A14.png)

Locate invokes the panel. Remove forgets only this path. Cancel preserves both Recents and the current document.

[Full resolution](A14.png) · [Chapter index](A.md)

## A15

**Unsupported content**

The input can be read but no supported archive reader recognises it.

![A15 · Unsupported content](A15.png)

Use Open As only for a deliberate alternative. Close leaves the current document intact. Keep this failure distinct from damaged data, a bad password or a permission error.

[Full resolution](A15.png) · [Chapter index](A.md)

## A16

**Request access to related files**

In a sandboxed build the archive refers to a volume outside the original grant.

![A16 · Request access to related files](A16.png)

Choose Folder requests access through the native panel. Recheck the required files within the granted scope. Cancel preserves unrelated permissions and never implies data corruption.

[Full resolution](A16.png) · [Chapter index](A.md)

## A17

**Recovered entries in a read-only listing**

Follow Scan for Entries from [A11](A.md#a11).

![A17 · Recovered entries in a read-only listing](A17.png)

Two local records were recovered. Keep the overall result unverified even if a member passes its own check. Allow eligible extraction elsewhere. Never save changes into the source.

[Full resolution](A17.png) · [Chapter index](A.md)

## A18

**Open by path**

Choose File › Open by Path. Paste a complete path into the dialog.

![A18 · Open by path](A18.png)

Enter starts the open. Do not lose literal spaces or reinterpret quoted names. If access requires the native panel, ask for that path. Escape returns to the invoking document.

[Full resolution](A18.png) · [Chapter index](A.md)

## A19

**Many open documents**

Attempt to open another document after reaching the process limit. This illustrates the cross-platform check in [#1167](https://github.com/stokaro/arcforge/issues/1167).

![A19 · Many open documents](A19.png)

Close some windows and retry the path. Do not classify resource exhaustion as a changed archive. Existing readers and staged edits remain usable.

[Full resolution](A19.png) · [Chapter index](A.md)

## A20

**Recent archives with matching names**

Choose File › Open Recent with two recent paths named Field notes.zip.

![A20 · Recent archives with matching names](A20.png)

Select by full path. Remove from Recents affects one record. Clear Recent Archives clears all eligible records. Retain only eligible, non-private sources.

[Full resolution](A20.png) · [Chapter index](A.md)

---

[B · Browse, search and select](B.md) · [All chapters](README.md)
