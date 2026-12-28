# D · Plan extraction and resolve conflicts

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [C · Inspect and preview files](C.md) · [E · Follow operations and recover output](E.md)

Design renders · 22 states. Select an ID in the text to follow a transition. The numbers identify states, including alternative outcomes.

- [D01. Choose what to extract](#d01-choose-what-to-extract)
- [D02. Drag to a pinned folder](#d02-drag-to-a-pinned-folder)
- [D03. Review the destination in the Inspector](#d03-review-the-destination-in-the-inspector)
- [D04. Expand the extraction options](#d04-expand-the-extraction-options)
- [D05. Validate the wrapper separately](#d05-validate-the-wrapper-separately)
- [D06. Inspect every output path](#d06-inspect-every-output-path)
- [D07. Resolve each collision](#d07-resolve-each-collision)
- [D08. Check the final names and changes](#d08-check-the-final-names-and-changes)
- [D09. Review a new collision](#d09-review-a-new-collision)
- [D10. Handle repeated names and invalid characters](#d10-handle-repeated-names-and-invalid-characters)
- [D11. Stop when the selection disappears](#d11-stop-when-the-selection-disappears)
- [D12. Plan a single file in a narrow window](#d12-plan-a-single-file-in-a-narrow-window)
- [D13. Explain an empty-folder selection](#d13-explain-an-empty-folder-selection)
- [D14. Calculate a large archive plan](#d14-calculate-a-large-archive-plan)
- [D15. Filter the proposed output](#d15-filter-the-proposed-output)
- [D16. Review metadata after resolving names](#d16-review-metadata-after-resolving-names)
- [D17. Inspect the download mark](#d17-inspect-the-download-mark)
- [D18. Show the effective output limits](#d18-show-the-effective-output-limits)
- [D19. Actions after successful extraction](#d19-actions-after-successful-extraction)
- [D20. Preserve the draft when options collapse](#d20-preserve-the-draft-when-options-collapse)
- [D21. Prevent replacement of the source archive](#d21-prevent-replacement-of-the-source-archive)
- [D22. Summarise a non-fatal mark warning](#d22-summarise-a-non-fatal-mark-warning)

## D01. Choose what to extract

Select Alpine lake.png, Shift-click First light.png and open the arrow next to Extract 3 files.

![ArcForge Windows · D01 · Choose what to extract](D01.png)

Open Extract to and pick Projects for [D03](D.md#d03-review-the-destination-in-the-inspector). Presets keep the explicit scope. Escape steps back one menu at a time without writing.

## D02. Drag to a pinned folder

Drag the same three files over Projects. Highlight only the eligible folder under the pointer.

![ArcForge Windows · D02 · Drag to a pinned folder](D02.png)

Drop to open [D03](D.md#d03-review-the-destination-in-the-inspector) with Projects selected. Escape or leaving the target removes the highlight. Dragging out to Explorer remains a separate action.

## D03. Review the destination in the Inspector

Pick Projects from [D01](D.md#d01-choose-what-to-extract) or drop the files on the pin in [D02](D.md#d02-drag-to-a-pinned-folder). One top-level folder makes direct placement the default.

![ArcForge Windows · D03 · Review the destination in the Inspector](D03.png)

Browse opens the Windows picker. Cancelling it keeps this draft. More options opens [D04](D.md#d04-expand-the-extraction-options), Show all opens [D06](D.md#d06-inspect-every-output-path) and Extract checks for conflicts before writing. Cancel restores the selection and Inspector.

## D04. Expand the extraction options

Choose More options in [D03](D.md#d03-review-the-destination-in-the-inspector). Keep the scope, destination and action buttons in view as the options scroll.

![ArcForge Windows · D04 · Expand the extraction options](D04.png)

Open a row to edit its settings, then return to the same scroll position. Fewer options keeps all values and summarises changes. Honour the preference to start in the full form.

## D05. Validate the wrapper separately

In [D03](D.md#d03-review-the-destination-in-the-inspector) turn on Create a subfolder, turn off Keep folder structure, then enter two path components.

![ArcForge Windows · D05 · Validate the wrapper separately](D05.png)

Keep focus in the name field and block Extract until it contains one valid child name. Entering Field notes previews C:\Projects\Field notes\Alpine lake.png. Keep both renames repeated flat names.

## D06. Inspect every output path

Choose Show all in [D03](D.md#d03-review-the-destination-in-the-inspector). Resolve the real targets without creating anything.

![ArcForge Windows · D06 · Inspect every output path](D06.png)

Back returns to the draft. Review conflicts opens [D07](D.md#d07-resolve-each-collision). A changed filter, scope or layout invalidates these paths and any decisions made against them.

## D07. Resolve each collision

Choose Review conflicts in [D06](D.md#d06-inspect-every-output-path). Keep both copies of Alpine lake.png, then open the action menu for Blue hour.png.

![ArcForge Windows · D07 · Resolve each collision](D07.png)

Replace if newer completes the review in [D08](D.md#d08-check-the-final-names-and-changes). Apply to all affects only compatible rows. Back drops the choices. Cancel, Escape or closing the review leaves the destination unchanged.

## D08. Check the final names and changes

Choose Replace if newer in [D07](D.md#d07-resolve-each-collision). Compare both dates and read the resulting path for each decision.

![ArcForge Windows · D08 · Check the final names and changes](D08.png)

Extract checks the destination again. A new collision opens [D09](D.md#d09-review-a-new-collision), otherwise writing begins in [E01](E.md#e01-track-a-foreground-extraction). Start the next extraction with Ask instead of either replacement policy.

## D09. Review a new collision

A folder called First light.png appears after [D08](D.md#d08-check-the-final-names-and-changes). Show only that new conflict and keep both earlier choices.

![ArcForge Windows · D09 · Review a new collision](D09.png)

Keep both proposes First light (2).png. Skip omits this item. Never offer Replace for a folder or the source archive. Recheck before [E01](E.md#e01-track-a-foreground-extraction). Cancel still writes nothing.

## D10. Handle repeated names and invalid characters

Flatten two folders into a new Prints folder and set If names repeat to Keep both. Open Show all.

![ArcForge Windows · D10 · Handle repeated names and invalid characters](D10.png)

Review both generated names. The safe Windows name can be accepted or skipped. Back lets the user restore the hierarchy, ask about repeats or skip the later file. Rebuild the preview after each change.

## D11. Stop when the selection disappears

With the three-file plan open, enter a search with no matches. Remove the hidden selection and invalidate its plan.

![ArcForge Windows · D11 · Stop when the selection disappears](D11.png)

Clear search and explicitly select entries again. Preserve destination and unrelated options, discard old replies and never substitute Extract all. A filter that excludes every output also blocks confirmation.

## D12. Plan a single file in a narrow window

Choose Extract 1 file when the list and the Inspector cannot fit side by side.

![ArcForge Windows · D12 · Plan a single file in a narrow window](D12.png)

Keep the same controls on a dedicated page. Back or Cancel restores the original list, focus and scroll. Extract checks the exact file shown. Leave the wrapper off to write directly into Projects.

## D13. Explain an empty-folder selection

Select the empty Exports folder, then choose Leave out empty folders. Keep the scope as one folder even though it holds no files.

![ArcForge Windows · D13 · Explain an empty-folder selection](D13.png)

Clear Leave out empty folders to preview C:\Projects\Exports. Never broaden the selection or create an empty wrapper as a side effect. Cancel returns focus to Exports.

## D14. Calculate a large archive plan

Choose Extract all for Portfolio.7z. Expand entries and reconcile filters on a worker while the archive remains available for browsing.

![ArcForge Windows · D14 · Calculate a large archive plan](D14.png)

Replace the indicator with exact counts and paths only for the current plan. Changing inputs or cancelling invalidates the earlier response. Block Extract until validation completes.

## D15. Filter the proposed output

Open Filters from More options in [D04](D.md#d04-expand-the-extraction-options). Exclude First light.png by name.

![ArcForge Windows · D15 · Filter the proposed output](D15.png)

Apply recalculates both the eligible count and bytes, and clears stale collision choices. Back discards this change. Preserve the three selected rows in the workspace.

## D16. Review metadata after resolving names

From Permissions and metadata request a review. Resolve conflicts before presenting the final targets.

![ArcForge Windows · D16 · Review metadata after resolving names](D16.png)

Show the actual target names, excluding skipped items and merged folders. Extract with metadata confirms this plan. Cancel returns to the draft. Keep inherited Windows permissions.

## D17. Inspect the download mark

Choose Download mark on a marked archive in [D04](D.md#d04-expand-the-extraction-options).

![ArcForge Windows · D17 · Inspect the download mark](D17.png)

Keep the mark by default. An explicit omission applies to this extraction. Changing defaults belongs in [J04](J.md#j04-extraction-defaults). A temporary copy for another app must retain the mark regardless of this choice.

## D18. Show the effective output limits

Open Output limits in [D04](D.md#d04-expand-the-extraction-options).

![ArcForge Windows · D18 · Show the effective output limits](D18.png)

Show effective values from the operation. Derive the reserve from the target volume. Recalculate after a destination change. Back leaves the plan intact. Insufficient space takes the [E10](E.md#e10-recover-before-the-first-write) route.

## D19. Actions after successful extraction

Choose After extraction from [D04](D.md#d04-expand-the-extraction-options). Turn on Show extracted files.

![ArcForge Windows · D19 · Actions after successful extraction](D19.png)

Save these choices in the draft. An incomplete extraction must never move the source. Imported programs need local approval in [J20](J.md#j20-local-approval-for-an-imported-program). Report any failed follow-up separately from extraction.

## D20. Preserve the draft when options collapse

Choose Fewer options after [D15](D.md#d15-filter-the-proposed-output) and [D19](D.md#d19-actions-after-successful-extraction).

![ArcForge Windows · D20 · Preserve the draft when options collapse](D20.png)

Show both the original selection and the smaller effective scope. More options reopens the same values. Extract 2 files runs a fresh check for these two targets only. Cancel discards the plan.

## D21. Prevent replacement of the source archive

An output called Field notes.zip would replace the open archive itself.

![ArcForge Windows · D21 · Prevent replacement of the source archive](D21.png)

Offer only Keep both or Skip. Never offer Replace or inherit it from Apply to all. Back lets the user choose a different folder. A file in place of a directory uses the same restricted set.

## D22. Summarise a non-fatal mark warning

A destination cannot save the download mark on the three new files.

![ArcForge Windows · D22 · Summarise a non-fatal mark warning](D22.png)

Keep the successful outputs. Surface the warning in both the status and the report. An unreadable source mark must instead stop before any file is created.

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [C · Inspect and preview files](C.md) · [E · Follow operations and recover output](E.md) · [Icon credits](NOTICES.md)
