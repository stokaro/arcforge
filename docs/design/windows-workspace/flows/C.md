# C · Inspect and preview files

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [B · Browse, search and select](B.md) · [D · Plan extraction and resolve conflicts](D.md)

Design renders · 20 states. Select an ID in the text to follow a transition. The numbers identify states, including alternative outcomes.

- [C01. Inspect a saved file](#c01-inspect-a-saved-file)
- [C02. Calculate a checksum](#c02-calculate-a-checksum)
- [C03. Copy a complete digest](#c03-copy-a-complete-digest)
- [C04. Raw bytes in the Inspector](#c04-raw-bytes-in-the-inspector)
- [C05. Text preview](#c05-text-preview)
- [C06. PDF page and navigation](#c06-pdf-page-and-navigation)
- [C07. Rendered document and source](#c07-rendered-document-and-source)
- [C08. An entry above the automatic budget](#c08-an-entry-above-the-automatic-budget)
- [C09. Full read in progress](#c09-full-read-in-progress)
- [C10. Detached preview](#c10-detached-preview)
- [C11. Browse images in full screen](#c11-browse-images-in-full-screen)
- [C12. Direct paged preview](#c12-direct-paged-preview)
- [C13. Read a range without claiming verification](#c13-read-a-range-without-claiming-verification)
- [C14. Prepare a compressed entry](#c14-prepare-a-compressed-entry)
- [C15. Partial image](#c15-partial-image)
- [C16. The source changed](#c16-the-source-changed)
- [C17. Open With](#c17-open-with)
- [C18. Confirm an external working copy](#c18-confirm-an-external-working-copy)
- [C19. Additional properties](#c19-additional-properties)
- [C20. Folder summary](#c20-folder-summary)

## C01. Inspect a saved file

Choose Info on [B02](B.md#b02-outline-and-keyboard-focus) and select SHA-256.

![ArcForge Windows · C01 · Inspect a saved file](C01.png)

The archived CRC32 is a recorded value. Packed ratio is packed size divided by original size. Compute reads the complete saved member in [C02](C.md#c02-calculate-a-checksum). More properties opens [C19](C.md#c19-additional-properties).

## C02. Calculate a checksum

Choose Compute for the saved entry.

![ArcForge Windows · C02 · Calculate a checksum](C02.png)

Stop, damage or source changes discard the calculation. Only a complete, current read enables Copy in [C03](C.md#c03-copy-a-complete-digest).

## C03. Copy a complete digest

After the read succeeds, choose Copy.

![ArcForge Windows · C03 · Copy a complete digest](C03.png)

Copy the complete digest without display wrapping. Keep focus on Copy, announce the result once and clear the confirmation on selection change. Values here are illustrative.

## C04. Raw bytes in the Inspector

Select Notes.txt and switch to Hex.

![ArcForge Windows · C04 · Raw bytes in the Inspector](C04.png)

Keep the byte offsets visible. Scroll to the end of the verified payload. Switching back to Preview gives [C05](C.md#c05-text-preview) without launching another app.

## C05. Text preview

Choose Preview for Notes.txt.

![ArcForge Windows · C05 · Text preview](C05.png)

Display the original UTF-8 text. Highlighting limits do not truncate the source. Space opens the same data in a separate window. Enter follows the configured open action.

## C06. PDF page and navigation

Select Overview.pdf.

![ArcForge Windows · C06 · PDF page and navigation](C06.png)

Render visible pages on a worker. Open the separate window to use Page Up and Page Down. If rendering fails, keep verified bytes available in Hex.

## C07. Rendered document and source

Choose README.md.

![ArcForge Windows · C07 · Rendered document and source](C07.png)

Rendered is inert. Embedded resources remain placeholders. Switch to Text for the original source or Hex for bytes. Mark a bounded rendering as truncated independently of integrity.

## C08. An entry above the automatic budget

Select a 42 MiB CSV in Surveys.zip.

![ArcForge Windows · C08 · An entry above the automatic budget](C08.png)

Above 25 MiB, ask before reading. Up to 64 MiB, Load full preview starts [C09](C.md#c09-full-read-in-progress). A larger eligible entry offers the paged route in [C12](C.md#c12-direct-paged-preview) or [C14](C.md#c14-prepare-a-compressed-entry).

## C09. Full read in progress

Choose Load full preview in [C08](C.md#c08-an-entry-above-the-automatic-budget).

![ArcForge Windows · C09 · Full read in progress](C09.png)

Stop returns to [C08](C.md#c08-an-entry-above-the-automatic-budget). A selection change invalidates pending work. Whole-file Text and Hex become available only after the complete read and applicable checks.

## C10. Detached preview

With a single image selected press Space.

![ArcForge Windows · C10 · Detached preview](C10.png)

Use the same verified data as the Inspector. Space, Escape or Close returns to the original row. Changing the archive or selection outside the viewer dismisses the window. Maximize the image view with the full-screen action.

## C11. Browse images in full screen

Choose Browse images in full screen and move Right from Alpine lake.png to Blue hour.png.

![ArcForge Windows · C11 · Browse images in full screen](C11.png)

Follow visible list order and skip hidden entries. Fit each new image. Zoom and pan within its bounded raster. Escape exits full screen first. On close the archive follows the last image.

## C12. Direct paged preview

Select a large, unencrypted Stored ZIP member.

![ArcForge Windows · C12 · Direct paged preview](C12.png)

Open paged preview reads a range on demand and enters [C13](C.md#c13-read-a-range-without-claiming-verification). The ordinary full-read action is unavailable. Extract remains a separate explicit operation.

## C13. Read a range without claiming verification

Open the first page from [C12](C.md#c12-direct-paged-preview).

![ArcForge Windows · C13 · Read a range without claiming verification](C13.png)

Page navigation preserves original byte offsets. Copy page applies only to the current representation. Choose Image for an eligible thumbnail. Stop returns to the byte page. Close releases the view.

## C14. Prepare a compressed entry

Open the separate viewer for a 144 MiB compressed log. Choose Prepare paged preview.

![ArcForge Windows · C14 · Prepare a compressed entry](C14.png)

Show progress while preparing a private copy. Stop cleans up incomplete work. Show page count and the actual verification result only after completion. Close releases the copy.

## C15. Partial image

The provider read the member but the decoder could render only part of its image.

![ArcForge Windows · C15 · Partial image](C15.png)

Keep the usable portion and explain the limitation independently of the archive check. Preserve Hex and the next-image action. Never label the picture complete.

## C16. The source changed

An external save changes the archive while the preview is loading.

![ArcForge Windows · C16 · The source changed](C16.png)

Invalidate the old bytes, hash and thumbnail. Reload must respect pending edits. Do not retry against a different member with the same name. The user can keep browsing the old listing.

## C17. Open With

On Blue hour.png, open the row menu and choose Open with.

![ArcForge Windows · C17 · Open With](C17.png)

List registered and packaged apps separately from the system default. Choosing Paint prepares a verified temporary copy. Always use applies to ArcForge only. Review preferences in [J06](J.md#j06-file-handling-and-preferred-applications).

## C18. Confirm an external working copy

Choose Open for an encrypted member in a different archive.

![ArcForge Windows · C18 · Confirm an external working copy](C18.png)

Confirm before handing the decrypted copy to an external application. Cancelling leaves no watch. After a successful open, use the update or recovery paths in [G10](G.md#g10-a-change-from-another-app)–[G11](G.md#g11-keep-the-edit-separately).

## C19. Additional properties

Choose More properties from [C01](C.md#c01-inspect-a-saved-file).

![ArcForge Windows · C19 · Additional properties](C19.png)

Expose full values independently of column visibility. Unknown values use an explicit unavailable state. Review the original encoded name via [H07](H.md#h07-read-a-legacy-file-name). Back restores Info and the prior scroll offset.

## C20. Folder summary

Select the Illustrations folder without selecting a child.

![ArcForge Windows · C20 · Folder summary](C20.png)

The panel aggregates four unique members. Extraction opens the folder plan. Ctrl-clicking one of the four children still yields four distinct files.

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [B · Browse, search and select](B.md) · [D · Plan extraction and resolve conflicts](D.md) · [Icon credits](NOTICES.md)
