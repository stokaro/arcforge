# N · Session and document lifetime

[Linux gallery](README.md) · [Compare commands](Commands.md) · [Acceptance tests](Acceptance.md) · [Credits](NOTICES.md)

> A compositor may refuse activation. Never force focus. The notification and directory refresh states illustrate UI behavior, subject to available services.

Proposed interaction states. Choose an ID to jump to a step. Each step includes the trigger, expected result and continuation.

- [N01–N04](#n01) · Activation, toolbar and directory refresh
- [N05–N06](#n05) · Hidden filesystem entries and identical archive paths
- [N07–N09](#n07) · Close and Quit with live work

## N01

**Activate an already open document**

Open a second archive from a file manager. The session bus is available.

![N01 · Activate an already open document](N01.png)

Reuse the matching profile and display session. Queue each request exactly once. Resolve relative paths in the sender. Preserve native bytes. An already represented archive activates its owner without duplicating pending edits.

[Full resolution](N01.png) · [Chapter index](N.md)

## N02

**Activation declined by the compositor**

Request another document from a launcher while the current one has staged changes.

![N02 · Activation declined by the compositor](N02.png)

Run the accepted command once even when the compositor declines focus. Do not steal focus or retry activation in a loop. A passive notification can point to the other window if appropriate. With no bus use a separate process.

[Full resolution](N02.png) · [Chapter index](N.md)

## N03

**Restore a hidden toolbar by keyboard**

Use View › Hide Toolbar. Reopen View with the keyboard.

![N03 · Restore a hidden toolbar by keyboard](N03.png)

Keep the title and menus. Give the reclaimed space to the content and keep the path and selection stable. Re-enable the toolbar without resetting its customization.

[Full resolution](N03.png) · [Chapter index](N.md)

## N04

**Interrupt a large directory scan**

Refresh a slow folder in Files while the current document has a selection.

![N04 · Interrupt a large directory scan](N04.png)

Keep previous rows during a pending scan. Completion for a collapsed or replaced location must not alter another folder. A partial result is labelled and can be refreshed. The archive table remains interactive.

[Full resolution](N04.png) · [Chapter index](N.md)

## N05

**Reveal hidden filesystem items**

With focus in the Files pane press Ctrl+H.

![N05 · Reveal hidden filesystem items](N05.png)

Toggle hidden items in the filesystem view. Do not change the active archive or silently broaden its operation scope. Filtered results and virtual entries keep separate identities.

[Full resolution](N05.png) · [Chapter index](N.md)

## N06

**Two records with an identical path**

Enable the Index column for a ZIP containing two different records named Reports/Notes.txt. Select index 41.

![N06 · Two records with an identical path](N06.png)

Changing sort or view must preserve the exact record. Preview, checksum, extraction and staged edits use its snapshot and ID. Duplicate output paths require the plan in [D10](D.md#d10).

[Full resolution](N06.png) · [Chapter index](N.md)

## N07

**Close during an active operation**

Request a window close while its archive is being extracted.

![N07 · Close during an active operation](N07.png)

Request stop once and wait for an authoritative terminal result. Report retained files in Activity. If the operation finished first, show its completed result. Other windows continue running.

[Full resolution](N07.png) · [Chapter index](N.md)

## N08

**Protect a changed decrypted copy**

Quit with a changed decrypted working copy that cannot be updated in place.

![N08 · Protect a changed decrypted copy](N08.png)

Name the archive only. Keep opens the native Save panel. Delete requires an explicit decision. Cancel aborts Quit and leaves the copy available. Resolve the next document only after this one is safe.

[Full resolution](N08.png) · [Chapter index](N.md)

## N09

**Quit with a working copy still in use**

The user requests Quit while another application holds a changed file dragged from the archive.

![N09 · Quit with a working copy still in use](N09.png)

Try Again after saving or closing the editor. Quit Anyway leaves the copy in the private folder for [G14](G.md#g14) at the next launch. Cancel stops the quit sequence. Do not promise that temporary storage survives a restart.

[Full resolution](N09.png) · [Chapter index](N.md)

---

[M · Adaptive layout, keyboard and accessibility](M.md) · [All chapters](README.md)
