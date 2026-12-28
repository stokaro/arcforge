# I · Finder, Quick Look extension and automation

[macOS gallery](README.md)  ·  [Commands](Commands.md)  ·  [Image credits](NOTICES.md)

> The selected build, access grants and format control availability. The read-only volume belongs to eligible direct builds. The Finder Quick Look extension is independent.

These are proposed macOS states. Choose an ID to jump to a step. Each step describes the trigger, the visible result and the expected continuation.

- **[I01–I05](#i01)** · Attach, browse and eject
- **[I06–I10](#i06)** · Slow reads, open handles and build restrictions
- **[I11–I15](#i11)** · Finder preview and configuration
- **[I16–I19](#i16)** · Services, Share, drag and Spotlight
- **[I20–I22](#i20)** · Shortcuts and noninteractive errors
- **[I23–I25](#i23)** · Drop files, select destinations and share

## I01

**Open as Folder in Finder**

Open a saved top-level archive in a direct build and choose File › Open as Folder in Finder.

![I01 · Open as Folder in Finder](I01.png)

Mount a read-only volume. Where a large archive needs preparation, show [I02](I.md#i02) first. An existing window and an attached volume have different lifetimes.

[Full resolution](I01.png) · [Chapter index](I.md)

## I02

**Prepare a read-only volume**

Start a volume for a large compressed archive such as Postcards.7z.

![I02 · Prepare a read-only volume](I02.png)

Stop cancels preparation. On success, open the root in Finder. Show which files are omitted before relying on the volume as a complete representation.

[Full resolution](I02.png) · [Chapter index](I.md)

## I03

**Read a member in Finder**

From the mounted Field notes volume, open Illustrations.

![I03 · Read a member in Finder](I03.png)

Read or copy an entry on demand. Extract to a writable destination before editing. Closing Finder does not eject the volume. Reopen or eject it from [I04](I.md#i04).

[Full resolution](I03.png) · [Chapter index](I.md)

## I04

**Manage open archive folders**

Open File › Archive Folders and choose the matching archive.

![I04 · Manage open archive folders](I04.png)

Show in Finder returns to the volume. Stop Reading appears only for an active request. Eject retires the chosen volume. Keep other volumes attached.

[Full resolution](I04.png) · [Chapter index](I.md)

## I05

**Eject one volume**

Select Eject in [I04](I.md#i04), or eject the volume in Finder.

![I05 · Eject one volume](I05.png)

Remove the view after successful ejection. Closing one document leaves its volume available if the app still has another window. If another app is reading, branch to [I07](I.md#i07).

[Full resolution](I05.png) · [Chapter index](I.md)

## I06

**Wait for a late solid member**

Finder asks for an entry near the end of a solid archive.

![I06 · Wait for a late solid member](I06.png)

Show the waiting member and work already read. Stop Reading returns an error to that reader. Extract starts ordinary extraction while the original request remains pending.

[Full resolution](I06.png) · [Chapter index](I.md)

## I07

**A program still uses the volume**

Eject Field notes while Preview is reading from it.

![I07 · A program still uses the volume](I07.png)

Cancel keeps it mounted. Close the file in Preview and retry. Eject Anyway can interrupt a read and requires a deliberate choice. Apply the same guard at Quit, also if ownership is uncertain.

[Full resolution](I07.png) · [Chapter index](I.md)

## I08

**The archive changed under Finder**

A different process replaces the source archive.

![I08 · The archive changed under Finder](I08.png)

Reject stale reads. Retire the volume when it is no longer in use. Open New Version validates the replacement as a new snapshot. Renaming a file alone is a different case.

[Full resolution](I08.png) · [Chapter index](I.md)

## I09

**Protected members are omitted**

Request a volume for an archive with a mix of protected and readable files.

![I09 · Protected members are omitted](I09.png)

Show omitted counts. Use Extract to obtain protected entries. Refuse hidden directories, all-encrypted content, nested or unsaved sources when required. Never publish decrypted files to a shared mount.

[Full resolution](I09.png) · [Chapter index](I.md)

## I10

**Explain the App Store boundary**

Inspect Open as Folder in Finder in the sandboxed edition.

![I10 · Explain the App Store boundary](I10.png)

Keep the unavailable route understandable. Browse in ArcForge or use its extraction panel. Do not direct users to change macOS privacy settings for this restriction.

[Full resolution](I10.png) · [Chapter index](I.md)

## I11

**Finder Quick Look**

Select Field notes.zip in Finder and press Space with the ArcForge extension active.

![I11 · Finder Quick Look](I11.png)

Expand folders and inspect names without launching the app. Open in ArcForge requests the same archive where supported. Space closes the panel. This surface is independent of the member viewer in [C10](C.md#c10).

[Full resolution](I11.png) · [Chapter index](I.md)

## I12

**Configure the Quick Look outline**

Control-click the header in [I11](I.md#i11).

![I12 · Configure the Quick Look outline](I12.png)

Name stays visible. Change columns or show hidden entries without resetting expansion. Option-click expands recursively. Keep encrypted and hidden counts and incomplete reasons in the status area.

[Full resolution](I12.png) · [Chapter index](I.md)

## I13

**An encrypted directory in Quick Look**

Preview a supported archive with encrypted names.

![I13 · An encrypted directory in Quick Look](I13.png)

The extension does not request credentials. Hand the source to the application for [A08](A.md#a08) or dismiss the panel. No protected item names may appear.

[Full resolution](I13.png) · [Chapter index](I.md)

## I14

**Other volumes needed**

Preview a split set in Finder.

![I14 · Other volumes needed](I14.png)

The extension can read only the previewed file. A missing-volume explanation remains appropriate even if the remaining parts are beside it. In the app, resolve the set or enter [A10](A.md#a10).

[Full resolution](I14.png) · [Chapter index](I.md)

## I15

**Quick Look in the Store build**

Preview a ZIP using the App Store extension.

![I15 · Quick Look in the Store build](I15.png)

Keep the read-only outline. Omit Open in ArcForge. Close the preview and open the file through Finder. Do not infer this build’s capabilities from direct-download screenshots.

[Full resolution](I15.png) · [Chapter index](I.md)

## I16

**Finder Services**

In Finder open Services on a supported archive.

![I16 · Finder Services](I16.png)

Extract with ArcForge uses normal destination review. Test with ArcForge checks the saved source without opening an editor. Compress with ArcForge takes selected files or folders into [F01](F.md#f01).

[Full resolution](I16.png) · [Chapter index](I.md)

## I17

**Finder Share to ArcForge**

Select four TIFFs in Finder and choose Share › ArcForge on a direct build.

![I17 · Finder Share to ArcForge](I17.png)

Pass the file URLs through the Compress service. A cold start waits for the app. Open one New Archive draft in [F01](F.md#f01). Cancel keeps the source files untouched. Do not offer this extension for text or web links.

[Full resolution](I17.png) · [Chapter index](I.md)

## I18

**Drag a member to Finder**

Drag Alpine lake.png to a writable Finder folder.

![I18 · Drag a member to Finder](I18.png)

Keep the archive unchanged. Fulfil the file promise using the verified member. Escape must not leave a partial draft. Finder handles its own destination choices. A paste into Finder also copies.

[Full resolution](I18.png) · [Chapter index](I.md)

## I19

**Return an archive from Spotlight**

Install the importer from the ArcForge menu in an eligible direct build. Search for Itinerary.txt after indexing completes.

![I19 · Return an archive from Spotlight](I19.png)

Open the containing archive to search its entries. Index names only. Skip protected archives and temporary copies. System support for ZIP and TAR is independent. Removal waits for reindexing.

[Full resolution](I19.png) · [Chapter index](I.md)

## I20

**Create and test in Shortcuts**

In an eligible signed build on macOS 15 or later, pass selected files into Create Archive and its result into Test Archive.

![I20 · Create and test in Shortcuts](I20.png)

Run without a document window. A successful creation returns the archive. A test returns status, message and damaged entries. Stop If Damaged ends the shortcut on a damaged result.

[Full resolution](I20.png) · [Chapter index](I.md)

## I21

**Extract into a chosen folder**

Pass the selected file and an output folder to Extract Archive.

![I21 · Extract into a chosen folder](I21.png)

Use explicit options over supported preset values. Existing targets require Keep Both or a reported conflict. The created folder feeds the next action. No interactive overwrite prompt.

[Full resolution](I21.png) · [Chapter index](I.md)

## I22

**Fail without a hidden password prompt**

Run the previous shortcut with an archive requiring credentials.

![I22 · Fail without a hidden password prompt](I22.png)

Return password_unavailable and stop the dependent action. Do not open a password sheet in another process. Use ArcForge interactively when credentials are required.

[Full resolution](I22.png) · [Chapter index](I.md)

## I23

**Drag ordinary files into a document**

Drag local Finder items over the open archive.

![I23 · Drag ordinary files into a document](I23.png)

Show the actual add target. Drop enters [G01](G.md#g01) for review even if the data is already available through a sandbox grant. A single archive instead branches to [A07](A.md#a07). Escape withdraws the target.

[Full resolution](I23.png) · [Chapter index](I.md)

## I24

**Choose a local destination from Finder**

Copy archive members, then focus a writable Finder folder.

![I24 · Choose a local destination from Finder](I24.png)

Paste makes independent files. Cancelling leaves the archive and pending history unchanged. Moving between two editable archive windows instead follows [G24](G.md#g24).

[Full resolution](I24.png) · [Chapter index](I.md)

## I25

**Share from the archive toolbar**

Open the Share control for a saved archive.

![I25 · Share from the archive toolbar](I25.png)

Offer only eligible system services for the active file. Dismissal restores the selection without sending anything. Keep the saved archive distinct from unsaved member edits and from the incoming extension in [I17](I.md#i17).

[Full resolution](I25.png) · [Chapter index](I.md)

---

[H · Tools, format decisions and file operations](H.md)  ·  [J · Settings, filters and presets](J.md)  ·  [All chapters](README.md)
