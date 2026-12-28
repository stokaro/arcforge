# J · Settings, filters and presets

[macOS gallery](README.md)  ·  [Commands](Commands.md)  ·  [Image credits](NOTICES.md)

These are proposed macOS states. Choose an ID to jump to a step. Each step describes the trigger, the visible result and the expected continuation.

- **[J01–J06](#j01)** · Appearance, toolbar, columns and defaults
- **[J07–J12](#j07)** · Formats, places, filters, presets and credentials
- **[J13–J16](#j13)** · Search, rules and importing presets
- **[J17–J21](#j17)** · Reset, consent and recovery
- **[J22–J24](#j22)** · Default apps, sandbox and invalid filters

## J01

**General and appearance**

Press Command-Comma or choose Settings from the ArcForge menu.

![J01 · General and appearance](J01.png)

Use a separate, modeless window. Apply preferences immediately. A change to the preview viewer affects the next detached preview. Command-W closes Settings and returns to the previous document without resetting it.

[Full resolution](J01.png) · [Chapter index](J.md)

## J02

**Customize the native toolbar**

Choose View › Customize Toolbar in the archive window.

![J02 · Customize the native toolbar](J02.png)

Use the AppKit customization palette. Drag items to reorder, remove or restore them. Offer the standard display modes. Done preserves the toolbar and existing archive selection. Keep the commands in menus when their toolbar items are absent.

[Full resolution](J02.png) · [Chapter index](J.md)

## J03

**Column visibility and order**

Choose Columns in Settings or edit visibility through the archive header.

![J03 · Column visibility and order](J03.png)

Name stays first and visible. Drag or use the arrow controls to reorder. Apply the result to the archive list, retain selection by entry identity and preserve manual widths when auto-sizing is off.

[Full resolution](J03.png) · [Chapter index](J.md)

## J04

**Extraction preferences**

Open Extracting in Settings.

![J04 · Extraction preferences](J04.png)

Retain the quarantine mark by default. Apply to Files is the Mac default for eligible AppleDouble records. A short or full sheet preference changes the next extraction. The existing draft keeps its own choices.

[Full resolution](J04.png) · [Chapter index](J.md)

## J05

**Creating and saving**

Choose Creating and Saving, then select Standard for ZIP writes.

![J05 · Creating and saving](J05.png)

No Limits is the default. Changing the profile applies to later writes without lifting the free-space reserve. Keep the initial form preference distinct from the values in an active creation draft.

[Full resolution](J05.png) · [Chapter index](J.md)

## J06

**Opening files and preferred editors**

Choose Opening Files with Field notes.zip active.

![J06 · Opening files and preferred editors](J06.png)

Review changes to the archive’s name interpretation before applying them. An excluded type can still be opened explicitly as an archive. Editors chosen here affect ArcForge. The system-wide default is managed separately in [J07](J.md#j07).

[Full resolution](J06.png) · [Chapter index](J.md)

## J07

**Formats and default application**

Select ZIP in Formats. Sort using the Format header.

![J07 · Formats and default application](J07.png)

Search extensions, aliases, formats, supported actions and handlers together. Keep the selected row when sorting. Always Open with ArcForge requests macOS confirmation where supported in [J22](J.md#j22). Details shows provider version and limits.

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

Use New Archives to edit Release in [J15](J.md#j15). Select Review copies and choose Edit for [J19](J.md#j19). Import opens [J16](J.md#j16) after file selection. The two defaults are independent. No Preset bypasses a default once.

[Full resolution](J10.png) · [Chapter index](J.md)

## J11

**Login Keychain**

Open Passwords on a Mac with a credential store.

![J11 · Login Keychain](J11.png)

Forget All opens [J17](J.md#j17). Archive › Forget Remembered Password applies only to the open document. Keep keychain operations asynchronous. A locked store must never prevent one-time access.

[Full resolution](J11.png) · [Chapter index](J.md)

## J12

**Concurrency and activity retention**

Choose Advanced.

![J12 · Concurrency and activity retention](J12.png)

Choose Automatic or a fixed limit of one to four. A higher limit can start queued work now. A lower one lets running work finish. Retain nothing, 100 or 1,000 reports. Show Activity opens the separate window. Reset Settings opens [J18](J.md#j18).

[Full resolution](J12.png) · [Chapter index](J.md)

## J13

**Search Settings by synonym**

Type “quarantine” in the Settings search field.

![J13 · Search Settings by synonym](J13.png)

Find the download mark by its name, explanation or synonym. Navigate to Extracting and reveal the match without toggling it. Return moves focus to the setting. Escape clears the query first and restores the previous page.

[Full resolution](J13.png) · [Chapter index](J.md)

## J14

**Select by filter and inspect matches**

Choose Edit › Select by Filter or open the PNG illustrations rules from [J09](J.md#j09).

![J14 · Select by filter and inspect matches](J14.png)

Recompute 250 ms after changes, including edits to the archive. Disable the actions until the current result is ready. Select reveals matches and clears the archive search. Extract uses these entries. Delete stages one undoable change. Keep unsaved rules until quit.

[Full resolution](J14.png) · [Chapter index](J.md)

## J15

**Creation preset and output pattern**

Edit Release under New Archives in [J10](J.md#j10). Enter Release-{name} in General.

![J15 · Creation preset and output pattern](J15.png)

Show the resulting filename before saving. Require exactly one {name} when a pattern is present. A typed output name in New Archive takes priority. Save updates only the preset. Cancel discards this editor’s draft.

[Full resolution](J15.png) · [Chapter index](J.md)

## J16

**Import preset names and collisions**

From [J10](J.md#j10) choose Import and select Studio presets.json in the Open panel.

![J16 · Import preset names and collisions](J16.png)

Validate the whole transfer file first. Accept at most 1 MiB and 100 presets total. A collision receives a number. One invalid record cancels the entire import. Preserve the existing preset, defaults and local approvals.

[Full resolution](J16.png) · [Chapter index](J.md)

## J17

**Forget all remembered passwords**

Choose Forget All in [J11](J.md#j11) or Archive › Forget All Remembered Passwords.

![J17 · Forget all remembered passwords](J17.png)

Cancel is initially focused. Confirmation removes ArcForge’s saved archive passwords, including moved archives. Open documents retain session access until they close. Report any keychain failure without disclosing a password.

[Full resolution](J17.png) · [Chapter index](J.md)

## J18

**Reset Settings and layout**

Choose Reset Settings in [J12](J.md#j12).

![J18 · Reset Settings and layout](J18.png)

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

In a direct distribution with presets, open Print handoff and select Afterward.

![J20 · Approve an imported program locally](J20.png)

Run nothing on import, edit or approval. Require approval on this Mac before use. Changing the program, arguments or timeout revokes that approval. An unapproved default is omitted with an explanation. The App Store variant follows [J23](J.md#j23).

[Full resolution](J20.png) · [Chapter index](J.md)

## J21

**Unreadable preferences**

Open Settings after an unreadable settings.json is detected.

![J21 · Unreadable preferences](J21.png)

Use safe defaults and keep the original file intact. Suspend activity persistence for an unreadable file. For a newer schema, retain supported choices only for this session. Reveal the settings file in Finder without rewriting it.

[Full resolution](J21.png) · [Chapter index](J.md)

## J22

**Confirm a default application**

On macOS 12 or later, choose Always Open with ArcForge for ZIP in [J07](J.md#j07).

![J22 · Confirm a default application](J22.png)

Use the system confirmation for each type that requires it. Preserve format search and selection. Refresh the actual default after each response, including partial approval. An unbundled application cannot offer this command.

[Full resolution](J22.png) · [Chapter index](J.md)

## J23

**Imported actions in the sandbox**

Open an imported preset containing a program in the Mac App Store edition.

![J23 · Imported actions in the sandbox](J23.png)

Leave the imported action in the file but block this preset. Offer Remove Programs instead of local approval. Save the edited preset before running it. Finder reveal, notifications and eligible source actions remain independent.

[Full resolution](J23.png) · [Chapter index](J.md)

## J24

**Invalid filter draft**

In [J14](J.md#j14) replace the name rule with an invalid size.

![J24 · Invalid filter draft](J24.png)

Clear old matches, mark the field and deactivate Select, Extract and Delete. Correcting the value rechecks the full rule. Start Over restores the saved version. Reopening retains an unsaved draft until quit.

[Full resolution](J24.png) · [Chapter index](J.md)

---

[I · Finder, Quick Look extension and automation](I.md)  ·  [K · Help, diagnostics and installation](K.md)  ·  [All chapters](README.md)
