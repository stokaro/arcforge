# N · Application menus and document lifetime

[macOS gallery](README.md)  ·  [Commands](Commands.md)  ·  [Image credits](NOTICES.md)

These are proposed macOS states. Choose an ID to jump to a step. Each step describes the trigger, the visible result and the expected continuation.

- **[N01–N04](#n01)** · Menu ownership, toolbar and appearance
- **[N05–N06](#n05)** · Hidden entries and duplicate identities
- **[N07–N09](#n07)** · Close and Quit with live work

## N01

**Application menu and distribution**

Open the ArcForge menu in a direct build with the full feature level and store available.

![N01 · Application menu and distribution](N01.png)

Settings opens [J01](J.md#j01). The level window belongs to [L03](L.md#l03). Install and Remove are mutually exclusive per component. Command-Q begins per-window resolution. The system owns Hide, Hide Others and Show All.

[Full resolution](N01.png) · [Chapter index](N.md)

## N02

**Target the correct document**

Open the Window menu with multiple archives in separate document windows.

![N02 · Target the correct document](N02.png)

A checkmark marks the current window. Selecting another document changes the active menu target. Minimize and Zoom preserve state. Activity stays independently available through Option-Command-0.

[Full resolution](N02.png) · [Chapter index](N.md)

## N03

**Use a hidden toolbar**

Press Option-Command-T to hide the toolbar.

![N03 · Use a hidden toolbar](N03.png)

The document title, window controls, navigation and menu commands remain accessible. Reveal the toolbar to recover the prior configuration and search. Keyboard Find must remain available.

[Full resolution](N03.png) · [Chapter index](N.md)

## N04

**Change appearance without changing the document**

Open View › Appearance while editing. The window follows the current dark system appearance.

![N04 · Change appearance without changing the document](N04.png)

Light and Dark override the current preference. System follows later changes. Preserve the active input, dirty flag, pending history, expansion and selected entry. Changing appearance cannot commit an edit.

[Full resolution](N04.png) · [Chapter index](N.md)

## N05

**Reveal hidden records**

Open a ZIP with a hidden record, then press Shift-Command-Period.

![N05 · Reveal hidden records](N05.png)

Keep hidden records visually distinguishable. Hiding them again drops any newly invisible selection. Never act on hidden members by reusing their former row numbers. Extraction scope remains explicit.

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

[M · Adaptive layout, keyboard and accessibility](M.md)  ·  [All chapters](README.md)
