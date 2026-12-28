# C · Inspect and preview files

[Linux gallery](README.md) · [Compare commands](Commands.md) · [Acceptance tests](Acceptance.md) · [Credits](NOTICES.md)

> Use the built-in viewer on Linux. [C24](C.md#c24)–[C26](C.md#c26) show a proposed large-PDF continuation subject to renderer and resource limits. Preserve Text, Hex and extraction without it. [C28](C.md#c28) is deferred under [#885](https://github.com/stokaro/arcforge/issues/885) and is outside baseline acceptance.

Proposed interaction states. Choose an ID to jump to a step. Each step includes the trigger, expected result and continuation.

- [C01–C03](#c01) · Properties and verified digests
- [C04–C07](#c04) · Bytes, text and documents
- [C08–C11](#c08) · Read budgets, image preview and full screen
- [C12–C16](#c12) · Paged, partial and obsolete previews
- [C17–C20](#c17) · Open With, disclosure, names and folders
- [C21–C26](#c21) · PDF, Markdown and large-document proposal
- [C27–C29](#c27) · Fallback, deferred companions and keyboard entry

## C01

**Information and recorded properties**

Choose Info for Alpine lake.png. Select SHA-256.

![C01 · Information and recorded properties](C01.png)

CRC32 identifies what the provider recorded. Compute reads the complete saved member in [C02](C.md#c02). A pending replacement must be saved before hashing its new data.

[Full resolution](C01.png) · [Chapter index](C.md)

## C02

**Hash the saved member**

Click Compute in [C01](C.md#c01).

![C02 · Hash the saved member](C02.png)

Stop requests cancellation. A changed source, cancellation or failed integrity check leaves no digest. Only a complete successful read leads to [C03](C.md#c03).

[Full resolution](C02.png) · [Chapter index](C.md)

## C03

**Copy the complete digest**

Choose Copy SHA-256 after completion.

![C03 · Copy the complete digest](C03.png)

Copy the entire value without display line breaks. Announce success after the pasteboard accepts it. The checksum values shown here are examples.

[Full resolution](C03.png) · [Chapter index](C.md)

## C04

**Hex in the Inspector**

Select Notes.txt and switch to Hex.

![C04 · Hex in the Inspector](C04.png)

Show the original offsets. Scroll to the end of the verified payload. Copying all eligible Hex runs off the UI thread. Space in this mode keeps the byte representation.

[Full resolution](C04.png) · [Chapter index](C.md)

## C05

**Read UTF-8 text**

Select Notes.txt on File.

![C05 · Read UTF-8 text](C05.png)

Keep the text available beyond the syntax highlighting budget. Open Preview Window shares the same verified payload. A click on a different row supersedes this read.

[Full resolution](C05.png) · [Chapter index](C.md)

## C06

**PDF on the File tab**

Select Overview.pdf.

![C06 · PDF on the File tab](C06.png)

Render visible pages on a worker. Open Preview Window uses the built-in viewer for an eligible document in [C21](C.md#c21). Preserve verified bytes in Hex when a page cannot render.

[Full resolution](C06.png) · [Chapter index](C.md)

## C07

**Read a rendered document**

Select README.md.

![C07 · Read a rendered document](C07.png)

Rendered Markdown and HTML are inert. Scripts, remote resources and links never execute. Keep the UTF-8 source and Hex available independently of block and text limits.

[Full resolution](C07.png) · [Chapter index](C.md)

## C08

**Ask before reading a large entry**

Select a 42 MiB CSV in Surveys.zip.

![C08 · Ask before reading a large entry](C08.png)

Automatic preview stops at 25 MiB. Up to 64 MiB offer Load Full Preview. A larger eligible member uses [C12](C.md#c12) or [C14](C.md#c14). Selection alone never starts a large read.

[Full resolution](C08.png) · [Chapter index](C.md)

## C09

**Complete read with cancellation**

Choose Load Full Preview in [C08](C.md#c08).

![C09 · Complete read with cancellation](C09.png)

Stop restores [C08](C.md#c08). Keep the Inspector focused when the button disappears. A later selection or source change discards any pending result.

[Full resolution](C09.png) · [Chapter index](C.md)

## C10

**Image in the built-in preview**

Press Space with a single eligible image selected in [B02](B.md#b02).

![C10 · Image in the built-in preview](C10.png)

The detached window uses the built-in viewer for a bounded raster. Hex always uses the original verified bytes. Space, Escape or Close returns to the row. Full Screen continues to [C11](C.md#c11).

[Full resolution](C10.png) · [Chapter index](C.md)

## C11

**Image browsing in full screen**

Choose View › Browse Images in Full Screen, then press Right.

![C11 · Image browsing in full screen](C11.png)

Skip hidden entries and non-images in the visible order. Fit each new image. Zoom and pan within a bounded raster. Escape leaves full screen before closing. Follow the last image in the archive.

[Full resolution](C11.png) · [Chapter index](C.md)

## C12

**Offer a paged read**

Choose a 180 MiB unencrypted Stored ZIP member.

![C12 · Offer a paged read](C12.png)

This exceeds the 64 MiB whole-entry budget. Open Paged Preview reads a range on request. The file stays explicitly unchecked.

[Full resolution](C12.png) · [Chapter index](C.md)

## C13

**Navigate a byte range**

Open the first page from [C12](C.md#c12).

![C13 · Navigate a byte range](C13.png)

Keep original byte offsets. Copy Page applies only to this page. Choose Image for an eligible thumbnail. Stop returns to the byte page. Closing releases the view.

[Full resolution](C13.png) · [Chapter index](C.md)

## C14

**Prepare a compressed entry**

Choose Prepare Paged Preview for a compressed log.

![C14 · Prepare a compressed entry](C14.png)

Stop releases the incomplete private copy. For an unknown size, omit the percentage. Show page count and verification status only when the worker establishes them. A source change invalidates this copy.

[Full resolution](C14.png) · [Chapter index](C.md)

## C15

**A partial image**

The provider read the member but the image decoder reports missing rows.

![C15 · A partial image](C15.png)

Keep the usable area. Distinguish incomplete image data from a failed archive check. Hex remains available if the payload passed verification. Full-screen navigation stays responsive.

[Full resolution](C15.png) · [Chapter index](C.md)

## C16

**Reject a stale preview**

An external save changes the archive while the worker is reading.

![C16 · Reject a stale preview](C16.png)

Clear the old thumbnail and digest. Offer a fresh open and honour the dirty-document guard. Do not retry a different entry with the same name.

[Full resolution](C16.png) · [Chapter index](C.md)

## C17

**Open With on Linux**

Right-click Blue hour.png and open the Open With submenu.

![C17 · Open With on Linux](C17.png)

Use the MIME default. Other Application asks the OpenURI portal. Hand out a checked copy only after an explicit open. An edit takes the [G10](G.md#g10) or [G11](G.md#g11) route.

[Full resolution](C17.png) · [Chapter index](C.md)

## C18

**Confirm an external decrypted copy**

Choose an external editor for a protected member.

![C18 · Confirm an external decrypted copy](C18.png)

Cancel creates no watch. After confirmation, give access to the chosen app and keep a recoverable working copy. A protected name must not enter Recents or diagnostics.

[Full resolution](C18.png) · [Chapter index](C.md)

## C19

**See original name evidence**

Expand Filename and Archive Metadata.

![C19 · See original name evidence](C19.png)

Read-only inspection reveals the original path and raw filename bytes. Archive › Filename Encoding opens [H07](H.md#h07) to review interpretation. Explicit conversion in [H08](H.md#h08) is a separate staged operation.

[Full resolution](C19.png) · [Chapter index](C.md)

## C20

**Folder totals and scope**

Select Illustrations instead of its first member.

![C20 · Folder totals and scope](C20.png)

Count descendants once. Ctrl-clicking an already included child must not duplicate output. Use Extract Selected for the effective scope.

[Full resolution](C20.png) · [Chapter index](C.md)

## C21

**PDF in the built-in viewer**

Press Space on File.pdf from [C06](C.md#c06).

![C21 · PDF in the built-in viewer](C21.png)

Share checked content between the Inspector and a resizable preview. Read the next page or switch to Hex in [C22](C.md#c22). Closing returns focus to the selected record.

[Full resolution](C21.png) · [Chapter index](C.md)

## C22

**Verify the original PDF bytes**

Switch to Hex in the PDF viewer.

![C22 · Verify the original PDF bytes](C22.png)

Keep the same document. Copy only the selected bytes. Returning to PDF restores the last page. Never start the external PDF application here.

[Full resolution](C22.png) · [Chapter index](C.md)

## C23

**Rendered Markdown**

Open Brief.md from a verified unencrypted ZIP in ArcForge.

![C23 · Rendered Markdown](C23.png)

Render the supported Markdown subset. Retain the source text and raw bytes. Do not fetch external assets.

[Full resolution](C23.png) · [Chapter index](C.md)

## C24

**A PDF beyond the normal preview limit**

Open a 120 MiB Stored PDF in paged preview.

![C24 · A PDF beyond the normal preview limit](C24.png)

Initially read only the byte window. The proposed Prepare PDF action explicitly requests a complete checked copy within policy. If unsupported, retain Text, Hex and extraction. Never render a prefix as the complete document.

[Full resolution](C24.png) · [Chapter index](C.md)

## C25

**Prepare a large PDF on request**

Choose Prepare PDF from [C24](C.md#c24).

![C25 · Prepare a large PDF on request](C25.png)

Stop or switching back to Text or Hex cancels unfinished work and preserves the byte page. Success opens [C26](C.md#c26). Do not start a full-document preview before integrity and document checks finish.

[Full resolution](C25.png) · [Chapter index](C.md)

## C26

**Return to a prepared PDF**

Finish the checked copy in [C25](C.md#c25).

![C26 · Return to a prepared PDF](C26.png)

Show the PDF beside the original byte views. Switching tabs reuses the finished file. Closing the preview releases it. A changed source invalidates the presentation.

[Full resolution](C26.png) · [Chapter index](C.md)

## C27

**Verified content with no renderer**

Select a readable binary member without an eligible viewer.

![C27 · Verified content with no renderer](C27.png)

Show a file icon and View in Hex. Reuse verified bytes when switching to Hex. Do not launch the associated application on selection.

[Full resolution](C27.png) · [Chapter index](C.md)

## C28

**An external open with related files**

Deferred interaction from [#885](https://github.com/stokaro/arcforge/issues/885). Explicitly open index.html in an archive with other regular files.

![C28 · An external open with related files](C28.png)

Only This File preserves the current single-copy route. Entire Archive would retain all relative paths under a private root. Cancel leaves no copy. Never ask on selection, preview or drag-out.

[Full resolution](C28.png) · [Chapter index](C.md)

## C29

**Keyboard access to the preview button**

Tab to Open Preview Window on the File tab with keyboard focus.

![C29 · Keyboard access to the preview button](C29.png)

Enter follows [C10](C.md#c10) with eligible images. Keep a labelled control even when the preview area shrinks. Tab to the next control without altering the archive selection.

[Full resolution](C29.png) · [Chapter index](C.md)

---

[B · Browse, search and select](B.md) · [D · Plan extraction](D.md) · [All chapters](README.md)
