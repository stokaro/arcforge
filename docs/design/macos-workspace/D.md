# D · Plan extraction

[macOS gallery](README.md)  ·  [Commands](Commands.md)  ·  [Image credits](NOTICES.md)

These are proposed macOS states. Choose an ID to jump to a step. Each step describes the trigger, the visible result and the expected continuation.

- **[D01–D05](#d01)** · Scope, destination and expansion
- **[D06–D10](#d06)** · Resolve names before writing
- **[D11–D15](#d11)** · Empty input, presets, large plans and filters
- **[D16–D20](#d16)** · Metadata, quarantine and follow-up actions
- **[D21–D24](#d21)** · Source protection and collision policy
- **[D25–D28](#d25)** · Preset entry, output limits and restoration

## D01

**Choose an extraction scope**

Select Alpine lake.png through First light.png. Open Archive in the menu bar.

![D01 · Choose an extraction scope](D01.png)

Extract Selected or Shift-Command-R uses those three files. Command-R uses the whole archive. A preset can prefill the destination. Escape returns to the list without changing the selection.

[Full resolution](D01.png) · [Chapter index](D.md)

## D02

**Choose a folder in the system panel**

Choose Extract Selected in [D01](D.md#d01) and navigate to Projects.

![D02 · Choose a folder in the system panel](D02.png)

Choose returns the selected directory URL to [D03](D.md#d03). Retain the sandbox grant where applicable. Cancel abandons this request and restores the original three rows. Selecting a file here is unavailable.

[Full resolution](D02.png) · [Chapter index](D.md)

## D03

**Review before writing**

Choose Projects in [D02](D.md#d02). One top-level folder suggests direct placement.

![D03 · Review before writing](D03.png)

The proposed short form keeps the effective output in sight. Show All opens [D06](D.md#d06) and More Options reveals [D04](D.md#d04). Extract rechecks the proposal. Cancel or Escape writes nothing and restores the selected files.

[Full resolution](D03.png) · [Chapter index](D.md)

## D04

**Expand extraction options**

Choose More Options in [D03](D.md#d03). The sheet grows in place and retains the current destination.

![D04 · Expand extraction options](D04.png)

Change scope or choose a policy. Continue opens [D28](D.md#d28). Output Limits opens [D27](D.md#d27). Fewer Options keeps the same draft. Preserve an explicit placement through later changes. The full-form preference opens here on the next request.

[Full resolution](D04.png) · [Chapter index](D.md)

## D05

**Correct a wrapper name**

Choose In a New Folder and type Print/Final as its name.

![D05 · Correct a wrapper name](D05.png)

Prevent confirmation and keep the insertion point in the name field. One valid component such as Print yields Projects/Print/Illustrations. Choosing another parent must preserve that explicit name.

[Full resolution](D05.png) · [Chapter index](D.md)

## D06

**Preview all resolved paths**

In [D03](D.md#d03) choose Show All. Resolve filenames against the actual volume before writing.

![D06 · Preview all resolved paths](D06.png)

Back returns to the sheet. Review Conflicts opens [D07](D.md#d07). Any change to scope, destination or relevant options invalidates this preview and its saved decisions.

[Full resolution](D06.png) · [Chapter index](D.md)

## D07

**Decide each conflict**

Open Review Conflicts in [D06](D.md#d06). Keep both versions of Alpine lake.png and open the action menu for Blue hour.png.

![D07 · Decide each conflict](D07.png)

Replace if Newer leads to [D08](D.md#d08). Only compatible rows accept Apply to All. Escape dismisses the pop-up first. Back drops choices and returns to the editable plan.

[Full resolution](D07.png) · [Chapter index](D.md)

## D08

**Check each final action**

Set Replace if Newer on the second conflict in [D07](D.md#d07).

![D08 · Check each final action](D08.png)

Extract checks the target again. A late conflict opens [D09](D.md#d09), otherwise writing begins at [E01](E.md#e01). An uncertain timestamp cannot authorise replacement. Return replacement policies to Ask for the next operation.

[Full resolution](D08.png) · [Chapter index](D.md)

## D09

**Handle a new collision**

A folder called First light.png appears after [D08](D.md#d08). Show the new question and preserve earlier decisions.

![D09 · Handle a new collision](D09.png)

Keep Both proposes First light 2.png. Confirm and recheck before [E01](E.md#e01). Skip leaves the folder alone. Replacing a directory with a file is unavailable. Cancel still writes nothing.

[Full resolution](D09.png) · [Chapter index](D.md)

## D10

**Distinguish repeated names on a Mac**

Flatten two folders into Prints on a case-insensitive volume. Choose Keep Both for repeated names and inspect the outputs.

![D10 · Distinguish repeated names on a Mac](D10.png)

Keep both records with separate output paths. A question mark is legal on this volume. Changing the folder invalidates this decision. Back lets the user preserve the folder hierarchy or skip the later file.

[Full resolution](D10.png) · [Chapter index](D.md)

## D11

**Do not broaden an empty selection**

Apply a filter in [D15](D.md#d15) that excludes all three selected files.

![D11 · Do not broaden an empty selection](D11.png)

Disable Extract. Edit Filters returns to the rules. Removing the filter recalculates the same three files. A preset or a stale result must never silently select the entire archive.

[Full resolution](D11.png) · [Chapter index](D.md)

## D12

**Start from a preset**

Choose Review Copies from [D25](D.md#d25). Change Entire Archive in [D26](D.md#d26) to 3 Selected Files.

![D12 · Start from a preset](D12.png)

Review resolves the preset folder and discloses its replacement and follow-up policies. Changes apply once. Unavailable folders require an explicit new choice. Cancel preserves the selection and previous settings.

[Full resolution](D12.png) · [Chapter index](D.md)

## D13

**Extract an empty folder**

Select only Exports in Packages.zip. Turn on Leave Out Empty Folders.

![D13 · Extract an empty folder](D13.png)

Turn the option off to create Projects/Exports. Otherwise nothing will be created. Preserve the folder scope despite a zero file count and never create an empty wrapper by accident.

[Full resolution](D13.png) · [Chapter index](D.md)

## D14

**Calculate a large plan**

Press Command-R to extract the contents of Surveys.7z. Choose Projects.

![D14 · Calculate a large plan](D14.png)

Show the currently measured count while a worker expands paths and checks the volume. Withhold percentages until the total is known. Cancel invalidates this generation. Show final paths only for the current inputs.

[Full resolution](D14.png) · [Chapter index](D.md)

## D15

**Apply a filter once**

From More Options in [D04](D.md#d04) choose Filters. Include PNGs and exclude First light.png.

![D15 · Apply a filter once](D15.png)

Apply recomputes the effective selection in [D20](D.md#d20). The draft must invalidate earlier collision decisions. Cancel returns to [D04](D.md#d04). If nothing qualifies, show [D11](D.md#d11).

[Full resolution](D15.png) · [Chapter index](D.md)

## D16

**Review times and permissions**

Request Review Metadata under Permissions and Metadata. Resolve name conflicts first.

![D16 · Review times and permissions](D16.png)

Extract with Metadata acts on these final paths. Restore explicit UTC times and supported permissions, stripping special permission bits. Skip merged and skipped records in this list. Cancel returns to the options. Report actual restored counts in [E13](E.md#e13).

[Full resolution](D16.png) · [Chapter index](D.md)

## D17

**Pass on the download mark**

Inspect the download mark on a browser download under More Options.

![D17 · Pass on the download mark](D17.png)

Keep quarantine on every created file and folder by default. Omit it only for an explicitly trusted extraction. External applications still receive marked copies. An unreadable source mark stops before the first write.

[Full resolution](D17.png) · [Chapter index](D.md)

## D18

**Apply verified AppleDouble metadata**

When macOS metadata is set to Ask, open an extraction that includes two verified companion records in Catalog.zip.

![D18 · Apply verified AppleDouble metadata](D18.png)

Apply to Files is the Mac default. Keep as ._ Files makes them distinct outputs. Leave Out skips them. Orphans remain ordinary files. Ask once before conflicts and metadata review. Cancel returns to the options without writing.

[Full resolution](D18.png) · [Chapter index](D.md)

## D19

**Choose what happens afterward**

Choose After Extraction from [D04](D.md#d04) and enable Show in Finder.

![D19 · Choose what happens afterward](D19.png)

Apply and collapse the options for [D20](D.md#d20). An extraction of only selected files keeps the source archive. The Mac App Store build omits external program actions. A post-action failure has a separate result in [E14](E.md#e14).

[Full resolution](D19.png) · [Chapter index](D.md)

## D20

**Return to a compact draft**

Apply [D15](D.md#d15) and [D19](D.md#d19). Choose Fewer Options.

![D20 · Return to a compact draft](D20.png)

Retain the three-row selection, but state that two files qualify. Extract validates those two outputs. More Options returns to the existing choices. Cancel discards the draft, without changing the saved filter.

[Full resolution](D20.png) · [Chapter index](D.md)

## D21

**Protect the source itself**

A member would replace the open archive in Downloads. The same guard covers another volume or a hard link to a source.

![D21 · Protect the source itself](D21.png)

Choose Keep Both to take the next free name or Skip. Never offer Replace or inherit it from Apply to All. Back changes the target. Recheck the underlying file identity immediately before publication.

[Full resolution](D21.png) · [Chapter index](D.md)

## D22

**Warn when a volume cannot retain the mark**

Extract to a shared folder that does not support quarantine attributes.

![D22 · Warn when a volume cannot retain the mark](D22.png)

Keep the completed files and show the warning in Activity. Show in Finder reveals the target. If a separate app requested the temporary copy, block that handoff and offer explicit extraction instead.

[Full resolution](D22.png) · [Chapter index](D.md)

## D23

**Choose an existing-file rule**

Open If a File Exists from [D04](D.md#d04). Move the pointer to Replace if Newer.

![D23 · Choose an existing-file rule](D23.png)

The checkmark remains on Ask until the action is selected. Escape restores the pop-up button. After extraction any replacement policy reverts to Ask. Existing folders instead allow Merge, Ask, Keep Both or Skip.

[Full resolution](D23.png) · [Chapter index](D.md)

## D24

**Choose the rule for flattened output**

Select In a New Folder, name it Prints and leave out the archive’s folders.

![D24 · Choose the rule for flattened output](D24.png)

When the same basename occurs more than once, use the dedicated repetition rule. Keep Both generates the names shown in [D10](D.md#d10). Re-enabling the folder structure removes this question without changing the wrapper name.

[Full resolution](D24.png) · [Chapter index](D.md)

## D25

**Use the Extract toolbar menu**

Open the arrow beside Extract. Review Copies is the current default.

![D25 · Use the Extract toolbar menu](D25.png)

Choose the named preset to inspect its archive-wide scope in [D26](D.md#d26). No Preset bypasses the default once. Edit Presets opens Settings. Escape restores the toolbar button.

[Full resolution](D25.png) · [Chapter index](D.md)

## D26

**Confirm a preset’s initial scope**

Choose Extract with Preset from Archive or Review Copies from [D25](D.md#d25). The preset starts with the entire archive, even with three highlighted rows.

![D26 · Confirm a preset’s initial scope](D26.png)

Select 3 Selected Files explicitly for [D12](D.md#d12). Otherwise the preset applies to the whole archive. A new named folder is proposed for several top-level items. Show All lists their resolved paths before writing.

[Full resolution](D26.png) · [Chapter index](D.md)

## D27

**Inspect the effective output limits**

Open Output Limits from the expanded extraction sheet.

![D27 · Inspect the effective output limits](D27.png)

Use actual volume measurements. Back keeps the draft intact. Changing the destination refreshes the reserve and invalidates the plan. A failed free-space check leads to [E10](E.md#e10).

[Full resolution](D27.png) · [Chapter index](D.md)

## D28

**Choose whether to restore metadata**

Press Continue in [D04](D.md#d04). Use this decision when no explicit preset already answers it.

![D28 · Choose whether to restore metadata](D28.png)

Extract keeps ordinary creation permissions and times. Review Metadata opens [D16](D.md#d16) after the macOS metadata choice and name conflicts, when applicable. Cancel returns to the expanded draft.

[Full resolution](D28.png) · [Chapter index](D.md)

---

[C · Inspector, Quick Look and external viewers](C.md)  ·  [E · Activity, cancellation and results](E.md)  ·  [All chapters](README.md)
