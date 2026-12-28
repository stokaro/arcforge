# D · Plan extraction

[Linux gallery](README.md) · [Compare commands](Commands.md) · [Acceptance tests](Acceptance.md) · [Credits](NOTICES.md)

> [D03](D.md#d03), [D06](D.md#d06) and [D08](D.md#d08) illustrate a proposed full output review before execution. Preserve existing preflight and late-conflict safety checks in both forms.

Proposed interaction states. Choose an ID to jump to a step. Each step includes the trigger, expected result and continuation.

- [D01–D05](#d01) · Scope, destination and expansion
- [D06–D10](#d06) · Resolve names before writing
- [D11–D15](#d11) · Empty input, presets, large plans and filters
- [D16–D20](#d16) · Metadata, shared folders and after-actions
- [D21–D24](#d21) · Source protection and collision policy
- [D25–D28](#d25) · Preset entry, output limits and restoration
- [D29–D31](#d29) · Access grants, local mappings and links

## D01

**Choose an extraction scope**

In Outline select Alpine lake.png through First light.png. Open the Archive menu.

![D01 · Choose an extraction scope](D01.png)

Extract Selected starts with the three highlighted files. Extract All explicitly includes the whole archive. A preset can prefill the destination. Escape returns to the list without changing the selection.

[Full resolution](D01.png) · [Chapter index](D.md)

## D02

**Choose a folder through the desktop portal**

Choose Extract Selected in [D01](D.md#d01). Navigate to Projects in the desktop folder chooser.

![D02 · Choose a folder through the desktop portal](D02.png)

The FileChooser portal owns this example. Use the actual returned directory and access grant in [D03](D.md#d03). If the portal fails, use the bundled GTK chooser where available. A deliberate cancellation must never trigger a second chooser. Keep the original three rows. [D29](D.md#d29) and [D30](D.md#d30) cover restricted or non-local targets.

[Full resolution](D02.png) · [Chapter index](D.md)

## D03

**Review before writing**

Choose Projects in [D02](D.md#d02). One top-level folder suggests direct placement.

![D03 · Review before writing](D03.png)

Show the resulting path under /home/alex/Projects. Show all opens [D06](D.md#d06) and More options reveals [D04](D.md#d04). Extract rechecks the proposal. Cancel or Escape writes nothing and restores the selected files.

[Full resolution](D03.png) · [Chapter index](D.md)

## D04

**Expand extraction options**

Choose More options in [D03](D.md#d03). The dialog grows in place and retains the current destination.

![D04 · Expand extraction options](D04.png)

Change scope or choose a policy. Continue opens [D28](D.md#d28). Output limits opens [D27](D.md#d27). Fewer options keeps the same draft. Preserve an explicit placement through later changes. The full-form preference opens here on the next request.

[Full resolution](D04.png) · [Chapter index](D.md)

## D05

**Correct a wrapper name**

Choose In a new folder and type Print/Final as its name.

![D05 · Correct a wrapper name](D05.png)

Prevent confirmation and keep the insertion point in the name field. One valid component such as Print yields Projects/Print/Illustrations. Choosing another parent must preserve that explicit name.

[Full resolution](D05.png) · [Chapter index](D.md)

## D06

**Preview all resolved paths**

In [D03](D.md#d03) choose Show all. Resolve filenames against the actual volume before writing.

![D06 · Preview all resolved paths](D06.png)

Back returns to the dialog. Review conflicts opens [D07](D.md#d07). Any change to scope, destination or relevant options invalidates this preview and its saved decisions.

[Full resolution](D06.png) · [Chapter index](D.md)

## D07

**Decide each conflict**

Open Review conflicts in [D06](D.md#d06). Keep both versions of Alpine lake.png and open the action menu for Blue hour.png.

![D07 · Decide each conflict](D07.png)

Replace if newer leads to [D08](D.md#d08). Only compatible rows accept Apply to all. Escape dismisses the pop-up first. Back drops choices and returns to the editable plan.

[Full resolution](D07.png) · [Chapter index](D.md)

## D08

**Check each final action**

Set Replace if newer on the second conflict in [D07](D.md#d07).

![D08 · Check each final action](D08.png)

Extract checks the target again. A late conflict opens [D09](D.md#d09), otherwise writing begins at [E01](E.md#e01). An uncertain timestamp cannot authorise replacement. Return replacement policies to Ask for the next operation.

[Full resolution](D08.png) · [Chapter index](D.md)

## D09

**Handle a new collision**

A folder called First light.png appears after [D08](D.md#d08). Show the new question and preserve earlier decisions.

![D09 · Handle a new collision](D09.png)

Keep both proposes First light (2).png. Confirm and recheck before [E01](E.md#e01). Skip leaves the folder alone. Replacing a directory with a file is unavailable. Cancel still writes nothing.

[Full resolution](D09.png) · [Chapter index](D.md)

## D10

**Resolve duplicate basenames on Linux**

Flatten two folders into Prints on an ext4 volume. Choose Keep both for repeated names and inspect the outputs.

![D10 · Resolve duplicate basenames on Linux](D10.png)

Keep both records with separate output paths. A question mark is valid here. On exFAT, the same character becomes an underscore in the preview and final name. Changing the folder invalidates this decision. Back lets the user preserve the folder hierarchy or skip the later file.

[Full resolution](D10.png) · [Chapter index](D.md)

## D11

**Do not broaden an empty selection**

Apply a filter in [D15](D.md#d15) that excludes all three selected files.

![D11 · Do not broaden an empty selection](D11.png)

Disable Extract. Edit filters returns to the rules. Removing the filter recalculates the same three files. A preset or a stale result must never silently select the entire archive.

[Full resolution](D11.png) · [Chapter index](D.md)

## D12

**Start from a preset**

Choose Review Copies from [D25](D.md#d25). Change Entire archive in [D26](D.md#d26) to 3 selected files.

![D12 · Start from a preset](D12.png)

Review resolves the preset folder and discloses its replacement and follow-up policies. Changes apply once. Unavailable folders require an explicit new choice. Cancel preserves the selection and previous settings.

[Full resolution](D12.png) · [Chapter index](D.md)

## D13

**Extract an empty folder**

Select only Exports in Packages.zip. Turn on Leave out empty folders.

![D13 · Extract an empty folder](D13.png)

Turn the option off to create Projects/Exports. Otherwise nothing will be created. Preserve the folder scope despite a zero file count and never create an empty wrapper by accident.

[Full resolution](D13.png) · [Chapter index](D.md)

## D14

**Calculate a large plan**

Choose Archive › Extract All for Surveys.7z. Choose Projects.

![D14 · Calculate a large plan](D14.png)

Show the currently measured count while a worker expands paths and checks the volume. Withhold percentages until the total is known. Cancel invalidates this generation. Show final paths only for the current inputs.

[Full resolution](D14.png) · [Chapter index](D.md)

## D15

**Apply a filter once**

From More options in [D04](D.md#d04) choose Filters. Include PNGs and exclude First light.png.

![D15 · Apply a filter once](D15.png)

Apply recomputes the effective selection in [D20](D.md#d20). The draft must invalidate earlier collision decisions. Cancel returns to [D04](D.md#d04). If nothing qualifies, show [D11](D.md#d11).

[Full resolution](D15.png) · [Chapter index](D.md)

## D16

**Review times and permissions**

Request Review metadata under Permissions and metadata. Resolve name conflicts first.

![D16 · Review times and permissions](D16.png)

Extract with metadata acts on these final paths. Restore explicit UTC times and supported permissions, stripping special permission bits. Skip merged and skipped records in this list. Cancel returns to the options. Report actual restored counts in [E13](E.md#e13).

[Full resolution](D16.png) · [Chapter index](D.md)

## D17

**Resolve a blocked replacement in a shared folder**

Choose Replace in a shared directory on a volume with ownership support. ArcForge cannot prepare a private copy on the same mount.

![D17 · Resolve a blocked replacement in a shared folder](D17.png)

Keep both or Skip resolves this row. Back changes the target. Recheck the stage and inherited group and ACL before publishing. A changed destination stops this replacement and leaves the existing file intact. Surface stage_unavailable in the technical report.

[Full resolution](D17.png) · [Chapter index](D.md)

## D18

**Handle verified AppleDouble companions**

Set macOS metadata to Ask. Open an extraction that includes two verified companion records in Catalog.zip.

![D18 · Handle verified AppleDouble companions](D18.png)

Linux leaves out verified companions by default. Keep as ._ files writes their exact bytes separately. Preserve orphaned, ambiguous and unrelated records as normal files. Ask once before finalizing target names. Cancelling leaves the draft unchanged.

[Full resolution](D18.png) · [Chapter index](D.md)

## D19

**Choose what happens afterward**

Choose After extraction from [D04](D.md#d04) and enable showing extracted files in the file manager.

![D19 · Choose what happens afterward](D19.png)

Apply and collapse the options for [D20](D.md#d20). An extraction of only selected files keeps the source archive. Check support before offering a notification, file manager or external action. A post-action failure has a separate result in [E14](E.md#e14).

[Full resolution](D19.png) · [Chapter index](D.md)

## D20

**Return to a compact draft**

Apply [D15](D.md#d15) and [D19](D.md#d19). Choose Fewer options.

![D20 · Return to a compact draft](D20.png)

Retain the three-row selection, but state that two files qualify. Extract validates those two outputs. More options returns to the existing choices. Cancel discards the draft, without changing the saved filter.

[Full resolution](D20.png) · [Chapter index](D.md)

## D21

**Protect the source itself**

A member would replace the open archive in Downloads. The same guard covers another volume or a hard link to a source.

![D21 · Protect the source itself](D21.png)

Choose Keep both to take the next free name or Skip. Never offer Replace or inherit it from Apply to all. Back changes the target. Recheck the underlying file identity immediately before publication.

[Full resolution](D21.png) · [Chapter index](D.md)

## D22

**Report a metadata limitation on exFAT**

Extract the three verified images to an exFAT drive after requesting directory metadata restoration.

![D22 · Report a metadata limitation on exFAT](D22.png)

Describe exactly what the destination could not retain. Preserve completed files. Show in Folder opens the actual output location and Details identifies the affected directory. Do not equate missing mode bits with corrupt image data.

[Full resolution](D22.png) · [Chapter index](D.md)

## D23

**Choose an existing-file rule**

Open If a file exists from [D04](D.md#d04). Move the pointer to Replace if newer.

![D23 · Choose an existing-file rule](D23.png)

The checkmark remains on Ask until the action is selected. Escape restores the pop-up button. After extraction any replacement policy reverts to Ask. Existing folders instead allow Merge, Ask, Keep both or Skip.

[Full resolution](D23.png) · [Chapter index](D.md)

## D24

**Choose the rule for flattened output**

Select In a new folder, name it Prints and leave out the archive’s folders.

![D24 · Choose the rule for flattened output](D24.png)

When the same basename occurs more than once, use the dedicated repetition rule. Keep both generates the names shown in [D10](D.md#d10). Re-enabling the folder structure removes this question without changing the wrapper name.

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

Select 3 selected files explicitly for [D12](D.md#d12). Otherwise the preset applies to the whole archive. A new named folder is proposed for several top-level items. Show all lists their resolved paths before writing.

[Full resolution](D26.png) · [Chapter index](D.md)

## D27

**Inspect the effective output limits**

Open Output limits from the expanded extraction dialog.

![D27 · Inspect the effective output limits](D27.png)

Use actual volume measurements. Back keeps the draft intact. Changing the destination refreshes the reserve and invalidates the plan. Insufficient space leads to [E10](E.md#e10). A volume reporting unknown capacity follows [E16](E.md#e16).

[Full resolution](D27.png) · [Chapter index](D.md)

## D28

**Choose whether to restore metadata**

Press Continue in [D04](D.md#d04). Use this decision when no explicit preset already answers it.

![D28 · Choose whether to restore metadata](D28.png)

By default, restore supported modification times and apply archived modes subject to the process umask. Review metadata opens [D16](D.md#d16) after the AppleDouble choice and any name conflicts. Preserve selected modes without privileged bits and report only verified results. Cancel returns to the expanded draft.

[Full resolution](D28.png) · [Chapter index](D.md)

## D29

**Recheck a destination grant**

Choose a directory from a sandboxed build. Its access grant expires while [D06](D.md#d06) calculates the output list.

![D29 · Recheck a destination grant](D29.png)

Discard the old plan and offer the folder chooser again. Use the returned handle and path, including any document-portal mapping. Changing target invalidates per-path answers. Cancel returns to the intact selection without attempting to access a nearby folder.

[Full resolution](D29.png) · [Chapter index](D.md)

## D30

**Choose an accessible filesystem destination**

A desktop picker returns a remote URL without a writable filesystem mapping.

![D30 · Choose an accessible filesystem destination](D30.png)

Explain the unsupported destination. Choose folder opens [D02](D.md#d02). A writable mounted network share or document-portal path can be considered on its own merits. Never reinterpret an escaped URI or display label as a native path. Cancel creates no fallback copy.

[Full resolution](D30.png) · [Chapter index](D.md)

## D31

**Inspect links and skipped special files**

Review a TAR containing regular files, two symbolic links and a named pipe.

![D31 · Inspect links and skipped special files](D31.png)

Keep an eligible relative link within the extraction root. Omit a link leading outside and never create a special file. A hard link can become a verified copy if unsupported, with a separate warning. Flattening requires a new target check. Show full details in Activity.

[Full resolution](D31.png) · [Chapter index](D.md)

---

[C · Inspect and preview files](C.md) · [E · Activity, cancellation and reports](E.md) · [All chapters](README.md)
