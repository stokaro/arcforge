# A · Open and recover an archive

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [B · Browse, search and select](B.md)

Design renders · 17 states. Select an ID in the text to follow a transition. The numbers identify states, including alternative outcomes.

- [A01. Start and recent archives](#a01-start-and-recent-archives)
- [A02. Drop Bar target](#a02-drop-bar-target)
- [A03. Batch test report](#a03-batch-test-report)
- [A04. Collect copied files](#a04-collect-copied-files)
- [A05. Open by path](#a05-open-by-path)
- [A06. Opening an archive](#a06-opening-an-archive)
- [A07. Open or add a dropped archive](#a07-open-or-add-a-dropped-archive)
- [A08. Unlock encrypted names](#a08-unlock-encrypted-names)
- [A09. Wrong password](#a09-wrong-password)
- [A10. Missing volume](#a10-missing-volume)
- [A11. Incomplete download](#a11-incomplete-download)
- [A12. Choose an interpretation](#a12-choose-an-interpretation)
- [A13. Locate a base image](#a13-locate-a-base-image)
- [A14. Unavailable recent file](#a14-unavailable-recent-file)
- [A15. Unsupported format](#a15-unsupported-format)
- [A16. An inaccessible source](#a16-an-inaccessible-source)
- [A17. Inspect a recovered listing](#a17-inspect-a-recovered-listing)

## A01. Start and recent archives

Launch without a file or press Ctrl+Alt+N.

![ArcForge Windows · A01 · Start and recent archives](A01.png)

Open recent or choose Open archive. New archive leads to [F01](F.md#f01-new-archive-in-one-step). A file passed at launch goes directly to [A06](A.md#a06-opening-an-archive).

## A02. Drop Bar target

Drag three archives over Test.

![ArcForge Windows · A02 · Drop Bar target](A02.png)

Drop queues each unique archive once. Moving off the tile clears the highlight. Escape cancels the drag.

## A03. Batch test report

The last queued test finishes.

![ArcForge Windows · A03 · Batch test report](A03.png)

OK returns to Start. The three individual reports stay in Activity. Nothing was extracted.

## A04. Collect copied files

Enable collection in an empty window, then copy files from two Explorer folders.

![ArcForge Windows · A04 · Collect copied files](A04.png)

New archive carries the reviewed inputs into [F01](F.md#f01-new-archive-in-one-step). Turning collection off stops listening. Clear removes only list entries.

## A05. Open by path

Use Open by path from the Open menu.

![ArcForge Windows · A05 · Open by path](A05.png)

Enter attempts this exact native path. Browse invokes the owned Windows file picker. Cancel keeps the active archive.

## A06. Opening an archive

A valid file is handed to ArcForge.

![ArcForge Windows · A06 · Opening an archive](A06.png)

Show indeterminate progress only while needed. Success opens [B01](B.md#b01-archive-without-a-selection). Cancel returns to the preceding window state.

## A07. Open or add a dropped archive

Drop Postcards.7z into the editable Field notes.zip window.

![ArcForge Windows · A07 · Open or add a dropped archive](A07.png)

Open uses the dirty-document guard. Add takes the file to the input review. Cancel keeps the existing selection.

## A08. Unlock encrypted names

Open a 7z archive with encrypted headers.

![ArcForge Windows · A08 · Unlock encrypted names](A08.png)

Unlock retries the same source. Remember is opt-in and available only with a credential store. Cancel restores the preceding document.

## A09. Wrong password

The password was rejected.

![ArcForge Windows · A09 · Wrong password](A09.png)

Focus returns to the cleared field. An invalid value is never saved. A damaged archive gets its own error.

## A10. Missing volume

Opening Survey.part1.rar requires the next part.

![ArcForge Windows · A10 · Missing volume](A10.png)

Choose file invokes the system picker and validates membership. A mismatch keeps this request open. Cancel preserves the previous document.

## A11. Incomplete download

Open a ZIP without its end record.

![ArcForge Windows · A11 · Incomplete download](A11.png)

Scan for entries attempts a read-only recovery. Reveal the source in Explorer to inspect the download. Cancel returns to the previous selection.

## A12. Choose an interpretation

ArcForge recognises an archive inside a PNG.

![ArcForge Windows · A12 · Choose an interpretation](A12.png)

Choose the detected archive explicitly or let Windows open the image. Escape discards the pending open.

## A13. Locate a base image

Open a delta WIM whose base image is unavailable.

![ArcForge Windows · A13 · Locate a base image](A13.png)

Choose the matching WIM to resolve dependent files. Later leaves the delta open and keeps the action in Info.

## A14. Unavailable recent file

Select a recent archive on a disconnected drive.

![ArcForge Windows · A14 · Unavailable recent file](A14.png)

Locate opens a picker. Remove forgets only this path. Cancel preserves both the recent entry and the current window.

## A15. Unsupported format

Choose a file whose content has no supported archive reader.

![ArcForge Windows · A15 · Unsupported format](A15.png)

Close restores the current document. Open as lets the user choose a specific interpretation. Do not retry an unrelated decoder silently or label the file damaged.

## A16. An inaccessible source

The operating system refuses access to an archive.

![ArcForge Windows · A16 · An inaccessible source](A16.png)

Retry the same path after access is restored. Choose file opens a new picker. Cancel keeps the current archive. Keep the operating system error available to diagnostics.

## A17. Inspect a recovered listing

Choose Scan for entries in [A11](A.md#a11-incomplete-download) and recover two complete local records.

![ArcForge Windows · A17 · Inspect a recovered listing](A17.png)

Label the whole listing unverified even when a member passes its own check. Permit eligible recovery to a separate destination. Disable archive editing. Closing leaves the damaged source intact.

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [B · Browse, search and select](B.md) · [Icon credits](NOTICES.md)
