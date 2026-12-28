# J · Preferences, filters and presets

[Linux gallery](README.md) · [Compare commands](Commands.md) · [Acceptance tests](Acceptance.md) · [Credits](NOTICES.md)

Proposed interaction states. Choose an ID to jump to a step. Each step includes the trigger, expected result and continuation.

- [J01–J06](#j01) · Appearance, toolbar, columns and defaults
- [J07–J12](#j07) · Formats, places, filters, presets and credentials
- [J13–J16](#j13) · Search, rules and importing presets
- [J17–J21](#j17) · Reset, consent and recovery
- [J22–J24](#j22) · Default apps, missing programs and invalid filters
- [J25–J27](#j25) · Secret Service and Plasma integration

## J01

**General and appearance**

Press Ctrl+Comma in a document or choose Edit › Preferences on a desktop other than KDE Plasma. On Plasma use Settings › Configure ArcForge in [J26](J.md#j26).

![J01 · General and appearance](J01.png)

Open one modeless preferences window. Apply and save changes immediately. Follow system style tracks the desktop appearance portal when available. Explicit Light and Dark remain usable without it. Closing preferences restores the previous document.

[Full resolution](J01.png) · [Chapter index](J.md)

## J02

**Customize the toolbar**

Choose View › Customize Toolbar in an archive.

![J02 · Customize the toolbar](J02.png)

Open the Toolbar page. Reorder with the pointer or Move up and Move down. Hiding the toolbar preserves its layout. A removed action remains available through its menu and Find a Command. Restore defaults resets the toolbar alone.

[Full resolution](J02.png) · [Chapter index](J.md)

## J03

**Column visibility and order**

Choose Columns in Preferences or edit visibility through the archive header.

![J03 · Column visibility and order](J03.png)

Name stays first and visible. Drag or use the arrow controls to reorder. Apply the result to the archive list, retain selection by entry identity and preserve manual widths when auto-sizing is off.

[Full resolution](J03.png) · [Chapter index](J.md)

## J04

**Extraction preferences**

Open Extracting from Preferences.

![J04 · Extraction preferences](J04.png)

Use Leave out for verified AppleDouble metadata by default on Linux. Keep as ._ files preserves the raw companions. Offer Ask each time. These preferences affect the next extraction. Keep the current draft unchanged.

[Full resolution](J04.png) · [Chapter index](J.md)

## J05

**Creating and saving**

Choose Creating and saving, then select Standard for ZIP writes.

![J05 · Creating and saving](J05.png)

No limits is the default. Changing the profile applies to later writes without lifting the free-space reserve. Keep the initial form preference distinct from the values in an active creation draft.

[Full resolution](J05.png) · [Chapter index](J.md)

## J06

**Opening files and preferred editors**

Choose Opening files with Field notes.zip active.

![J06 · Opening files and preferred editors](J06.png)

Review changes to the archive’s name interpretation before applying them. An excluded type can still be opened explicitly as an archive. Editors chosen here affect ArcForge. The system-wide default is managed separately in [J07](J.md#j07).

[Full resolution](J06.png) · [Chapter index](J.md)

## J07

**Formats and default application**

Select ZIP in Formats. Sort using the Format header.

![J07 · Formats and default application](J07.png)

Search extensions, aliases, formats, supported actions and handlers together. Keep the selected row when sorting. Always open with ArcForge offers a scoped association change in [J22](J.md#j22) when the installed desktop entry is available. Details shows provider version and limits.

[Full resolution](J07.png) · [Chapter index](J.md)

## J08

**Favorite folders and offline volumes**

Choose Places or edit the sidebar’s favorite folders.

![J08 · Favorite folders and offline volumes](J08.png)

Use the system folder chooser. Reordering updates the sidebar and destination menus. Preserve temporarily offline entries. Renaming a label or removing a favorite never changes its folder on disk.

[Full resolution](J08.png) · [Chapter index](J.md)

## J09

**Manage saved filters**

Choose Filters and select PNG illustrations.

![J09 · Manage saved filters](J09.png)

Open the rules and affected entries in [J14](J.md#j14). Duplicate creates a separate filter. Copy as JSON uses the command-line format. Keep filters from a newer version intact. Reconcile changes made in other windows when focus returns.

[Full resolution](J09.png) · [Chapter index](J.md)

## J10

**Creation and extraction presets**

Choose Presets. Set Inbox as the default for Extraction.

![J10 · Creation and extraction presets](J10.png)

Use New archives to edit Release in [J15](J.md#j15). Select Review copies and choose Edit for [J19](J.md#j19). Import opens [J16](J.md#j16) after file selection. The two defaults are independent. No preset bypasses a default once.

[Full resolution](J10.png) · [Chapter index](J.md)

## J11

**Desktop keyring**

Open Passwords with a working freedesktop Secret Service.

![J11 · Desktop keyring](J11.png)

Use the available desktop service, including GNOME Keyring, KWallet or KeePassXC when configured. Keep every service call asynchronous. Forget all opens [J17](J.md#j17). If the service is absent, use [J25](J.md#j25). A refused unlock follows [J27](J.md#j27).

[Full resolution](J11.png) · [Chapter index](J.md)

## J12

**Concurrency and activity retention**

Choose Advanced.

![J12 · Concurrency and activity retention](J12.png)

Choose Automatic or a fixed limit of one to four. A higher limit can start queued work now. A lower one lets running work finish. Retain nothing, 100 or 1,000 reports. Show activity opens the separate window. Reset settings opens [J18](J.md#j18).

[Full resolution](J12.png) · [Chapter index](J.md)

## J13

**Search preferences by synonym**

Enter AppleDouble in Search preferences.

![J13 · Search preferences by synonym](J13.png)

Reveal the matching extraction setting without changing the radio choice. Move focus to the result with Enter. Escape clears this search first and restores the previous page. Keep archive and sidebar queries independent.

[Full resolution](J13.png) · [Chapter index](J.md)

## J14

**Select by filter and inspect matches**

Choose Edit › Select by Filter or open the PNG illustrations rules from [J09](J.md#j09).

![J14 · Select by filter and inspect matches](J14.png)

Recompute 250 ms after changes, including edits to the archive. Disable the actions until the current result is ready. Select reveals matches and clears the archive search. Extract uses these entries. Delete stages one undoable change. Keep unsaved rules until quit.

[Full resolution](J14.png) · [Chapter index](J.md)

## J15

**Creation preset and output pattern**

Edit Release under New archives in [J10](J.md#j10). Enter Release-{name} in General.

![J15 · Creation preset and output pattern](J15.png)

Show the resulting filename before saving. Require exactly one {name} when a pattern is present. A typed output name in New Archive takes priority. Save updates only the preset. Cancel discards this editor’s draft.

[Full resolution](J15.png) · [Chapter index](J.md)

## J16

**Import preset names and collisions**

From [J10](J.md#j10) choose Import and select Studio presets.json in the file chooser.

![J16 · Import preset names and collisions](J16.png)

Validate the whole transfer file first. Accept at most 1 MiB and 100 presets total. A collision receives a number. One invalid record cancels the entire import. Preserve the existing preset, defaults and local approvals.

[Full resolution](J16.png) · [Chapter index](J.md)

## J17

**Forget all remembered passwords**

Choose Forget all on the Passwords page when a keyring is available.

![J17 · Forget all remembered passwords](J17.png)

Keep Cancel as the default. Delete only the entries created by ArcForge. The current document retains access until it closes. Report any service failure without exposing a password or protected names.

[Full resolution](J17.png) · [Chapter index](J.md)

## J18

**Reset settings and layout**

Choose Reset settings in [J12](J.md#j12).

![J18 · Reset settings and layout](J18.png)

Keep Cancel as the default. Confirmation restores preferences, pane geometry and favorite folders and removes saved filters. Leave archives and remembered passwords alone. If saving fails, preserve the current configuration.

[Full resolution](J18.png) · [Chapter index](J.md)

## J19

**Extraction preset and inherited options**

Choose Review copies in [J10](J.md#j10) and open its editor.

![J19 · Extraction preset and inherited options](J19.png)

Set destination, placement, collisions, filter, protection, metadata and post-actions independently. Save affects subsequent uses of this preset. Cancel returns to the selected preset without modifying a running plan.

[Full resolution](J19.png) · [Chapter index](J.md)

## J20

**Approve an imported program locally**

Open Print handoff after importing the preset in [J16](J.md#j16). Choose Afterward.

![J20 · Approve an imported program locally](J20.png)

Review the full path, arguments and timeout. Import, edit and approval run nothing. Any change to the executable path, arguments or timeout revokes the approval. Launch only the approved program directly. If it cannot be used, see [J23](J.md#j23).

[Full resolution](J20.png) · [Chapter index](J.md)

## J21

**Unreadable preferences**

Open Preferences after an unreadable settings.json is detected.

![J21 · Unreadable preferences](J21.png)

Use safe defaults and keep the original file intact. Suspend activity persistence for an unreadable file. For a newer schema, retain supported choices only for this session. Reveal the settings file in the file manager without rewriting it.

[Full resolution](J21.png) · [Chapter index](J.md)

## J22

**Set a default application**

Choose Always open with ArcForge for ZIP in [J07](J.md#j07) when the desktop entry is installed.

![J22 · Set a default application](J22.png)

Confirm this change for the selected type only. Apply through gio mime or xdg-mime if gio is missing. Read back the effective handler before reporting success. On failure retain the previous display and search. A missing entry leads to [K06](K.md#k06).

[Full resolution](J22.png) · [Chapter index](J.md)

## J23

**Unavailable preset program**

Open an imported preset whose program is missing or inaccessible in this package.

![J23 · Unavailable preset program](J23.png)

Preserve the imported record. Offer a supported executable chooser or removal of the step. The replacement needs its own approval. Cancellation keeps the old draft. Never attempt to escape a sandbox or invoke a shell.

[Full resolution](J23.png) · [Chapter index](J.md)

## J24

**Invalid filter draft**

In [J14](J.md#j14) replace the name rule with an invalid size.

![J24 · Invalid filter draft](J24.png)

Clear old matches, mark the field and deactivate Select, Extract and Delete. Correcting the value rechecks the full rule. Start Over restores the saved version. Reopening retains an unsaved draft until quit.

[Full resolution](J24.png) · [Chapter index](J.md)

## J25

**Session without a keyring**

Open a protected archive in a desktop session without a Secret Service.

![J25 · Session without a keyring](J25.png)

Request an ordinary one-time password. Omit the remember control and Passwords page. Keep verified access scoped to this document. Never store a password in the preferences file, archive history or log. Cancel leaves the previous document active.

[Full resolution](J25.png) · [Chapter index](J.md)

## J26

**Configure ArcForge on Plasma**

On KDE Plasma, press Alt+S to open Settings.

![J26 · Configure ArcForge on Plasma](J26.png)

Configure ArcForge opens the same preferences as Ctrl+Comma or Edit › Preferences on other desktops. Preserve the active page and its current search. A command search for settings or preferences finds this route. Escape returns focus to the document.

[Full resolution](J26.png) · [Chapter index](J.md)

## J27

**Keyring access declined**

Cancel the desktop keyring unlock request and open Postcards.7z with a verified one-time password. Retry remembering it while the keyring is still locked.

![J27 · Keyring access declined](J27.png)

A failed credential write must not undo the successful open or claim storage. Keep the document usable. Do not retry the keyring in a loop. The next open may request a password again.

[Full resolution](J27.png) · [Chapter index](J.md)

---

[I · File managers, mounts and transfers](I.md) · [K · Help, diagnostics and setup](K.md) · [All chapters](README.md)
