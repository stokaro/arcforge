# I · File managers, mounts and transfers

[Linux gallery](README.md) · [Compare commands](Commands.md) · [Acceptance tests](Acceptance.md) · [Credits](NOTICES.md)

> Host surfaces are illustrative. Keep the system file manager and its own handlers. [I04](I.md#i04), [I06](I.md#i06) and [I30](I.md#i30) include proposed management and recovery details. The mount mechanism and the available commands depend on the package.

Proposed interaction states. Choose an ID to jump to a step. Each step includes the trigger, expected result and continuation.

- [I01–I05](#i01) · Attach, browse and unmount
- [I06–I10](#i06) · Slow reads, open handles and build restrictions
- [I11–I15](#i11) · Consent, invalidation, nesting and missing FUSE
- [I16–I20](#i16) · Files, Dolphin, Thunar, Nemo and drops
- [I21–I25](#i21) · URI transfer, hover, clipboard and Wayland
- [I26–I30](#i26) · Application handoff, folder limits and mount recovery

## I01

**Open as Folder**

Open the saved top-level archive and choose File › Open as Folder.

![I01 · Open as Folder](I01.png)

Check support in this package, source and session. Staged changes lead to [I08](I.md#i08). Start a distinct read-only mount and present it to the file manager. See [I09](I.md#i09) for protected content.

[Full resolution](I01.png) · [Chapter index](I.md)

## I02

**Attach the selected archive**

The FUSE helper is starting for Field notes.zip.

![I02 · Attach the selected archive](I02.png)

Do not expand the entire archive. Verify the source and build the index before handing the mount path to the file manager. A failure leaves the document usable. Cancel retires any unused provisional mount.

[Full resolution](I02.png) · [Chapter index](I.md)

## I03

**Read a file in the file manager**

After [I02](I.md#i02), enter Illustrations in Files.

![I03 · Read a file in the file manager](I03.png)

Opening one member requests its data. A range read does not prove that the whole archive passed Test. Copy creates independent output. Closing the document does not unmount this folder.

[Full resolution](I03.png) · [Chapter index](I.md)

## I04

**Manage desktop and CLI mounts**

Choose File › Mounted Archives with two same-named sources.

![I04 · Manage desktop and CLI mounts](I04.png)

Use the exact mount path returned for this session. Open Folder reuses the attachment. Unmount targets only one row. The proposed list shows CLI and GUI mounts together. Listing must not prolong idle lifetime.

[Full resolution](I04.png) · [Chapter index](I.md)

## I05

**Unmount the last folder**

Close open files and leave the folder in the file manager. Unmount the last remaining row.

![I05 · Unmount the last folder](I05.png)

Refresh only after confirmed unmount. An empty list is a valid result. Return to the archive and keep its document selection.

[Full resolution](I05.png) · [Chapter index](I.md)

## I06

**A long solid read**

Open a late member of a solid archive. A reader is still waiting.

![I06 · A long solid read](I06.png)

Proposed status for helper versions that report read activity. Other files stay readable. Interrupt the reader to stop its request. Offer ordinary extraction as an alternative. Never invent throughput or a deadline.

[Full resolution](I06.png) · [Chapter index](I.md)

## I07

**Unmount refused while busy**

Try to unmount the first folder while it is in use.

![I07 · Unmount refused while busy](I07.png)

Keep the mount and other readers alive. Close the reading application and navigate out of the directory, then retry. Do not silently force unmount.

[Full resolution](I07.png) · [Chapter index](I.md)

## I08

**Pending edits before mounting**

Open as Folder while a member rename is pending.

![I08 · Pending edits before mounting](I08.png)

Offer to save, discard or cancel. Continue only with an accepted saved revision. A failed save keeps the staged change and must not mount the stale source.

[Full resolution](I08.png) · [Chapter index](I.md)

## I09

**Protected files in a public listing**

Choose Open as Folder on a ZIP whose member names are public but some contents are encrypted.

![I09 · Protected files in a public listing](I09.png)

Keep Files Locked exposes ordinary entries only for reading. Protected reads fail with EACCES. Unlock for This Folder asks for separate consent even if this document is already unlocked. Never prompt a background reader.

[Full resolution](I09.png) · [Chapter index](I.md)

## I10

**Flatpak mount restriction**

Inspect the unavailable folder action in Flatpak.

![I10 · Flatpak mount restriction](I10.png)

Keep Open as Folder visible and disabled with its reason. Browse or extract in place. Eligible AppImage, DEB and RPM installations may mount. Snap omits folder commands. Never ask for a host service or broader sandbox access.

[Full resolution](I10.png) · [Chapter index](I.md)

## I11

**Encrypted member names**

Choose Open as Folder for a 7z with encrypted headers.

![I11 · Encrypted member names](I11.png)

Default to Cancel. To share, request a per-folder decision and use an approved password dialog. Keep names and passwords out of diagnostics. A previous unlock in the workspace does not count.

[Full resolution](I11.png) · [Chapter index](I.md)

## I12

**Source changed during a read**

Another process replaces the mounted archive.

![I12 · Source changed during a read](I12.png)

Stop serving the stale snapshot. A new mount requires reopening the changed source. Retain the report for the old session. A verified ordinary same-filesystem move is distinct from replacement.

[Full resolution](I12.png) · [Chapter index](I.md)

## I13

**Open a nested folder by address**

Use Ctrl+L in Dolphin. Append ! to the name of the nested Atlas.zip and press Enter.

![I13 · Open a nested folder by address](I13.png)

Open its virtual directory without adding a fake row to the parent. Copying Atlas.zip still copies the archive. Alt+Left returns to Library. A real name ending in ! wins.

[Full resolution](I13.png) · [Chapter index](I.md)

## I14

**Return to the real nested archive**

Use Alt+Left in [I13](I.md#i13). Select Atlas.zip.

![I14 · Return to the real nested archive](I14.png)

The physical member remains a ZIP. Keep its exact bytes when copying its parent. For locked or ambiguous input, links or the nesting limit, offer ArcForge browsing instead of a misleading virtual entry.

[Full resolution](I14.png) · [Chapter index](I.md)

## I15

**FUSE is unavailable**

Choose Open as Folder from an eligible host package where the helper cannot access FUSE.

![I15 · FUSE is unavailable](I15.png)

Show the failed prerequisite in Desktop Setup. Keep editing and extraction available. Never ask for administrator rights or change runtime directory permissions.

[Full resolution](I15.png) · [Chapter index](I.md)

## I16

**Open With in GNOME Files**

Use Open With on a local ZIP with the DEB or RPM installed.

![I16 · Open With in GNOME Files](I16.png)

ArcForge opens the document. The separate ArcForge (as Folder) handler passes one eligible path to [I01](I.md#i01). Respect the existing default. Thunar and Nemo use the same registered choice.

[Full resolution](I16.png) · [Chapter index](I.md)

## I17

**Dolphin archive actions**

Open the actions menu on one local registered archive in Dolphin.

![I17 · Dolphin archive actions](I17.png)

Extract follows [D01](D.md#d01) and the effective preset. Test runs against the saved source. Open as Folder follows [I01](I.md#i01). Reuse an existing owning document where appropriate. Keep the default double-click action.

[Full resolution](I17.png) · [Chapter index](I.md)

## I18

**Create from a file manager selection**

Select four local images in Dolphin. Choose Compress with ArcForge.

![I18 · Create from a file manager selection](I18.png)

Seed a separate [F01](F.md#f01) draft. Keep a previously edited archive open. Use the actual supplied input names. Do not mount or extract the selected files.

[Full resolution](I18.png) · [Chapter index](I.md)

## I19

**Drop local files on an archive folder**

Drag two files over Illustrations in an editable document.

![I19 · Drop local files on an archive folder](I19.png)

A visible drop location belongs to this window. Apply the same add review [G01](G.md#g01) under X11 and Wayland. Never infer a different target from a different window. Escape removes the target.

[Full resolution](I19.png) · [Chapter index](I.md)

## I20

**Drop Bar after a delayed offer**

Hold a drag over an extraction preset in a native Wayland session.

![I20 · Drop Bar after a delayed offer](I20.png)

Keep the last known position while waiting for the URI list. Run the preset only after an eligible drop. If there is no position use the ordinary open route. Cancelling leaves the document intact.

[Full resolution](I20.png) · [Chapter index](I.md)

## I21

**Send selected files to a receiver**

Drag two ordinary archive files to a file manager. The program accepts their URI list.

![I21 · Send selected files to a receiver](I21.png)

Report Sent file paths only. The receiver controls its destination. Keep the archive unchanged. Do not assert that a receiver consumed bytes or persisted them.

[Full resolution](I21.png) · [Chapter index](I.md)

## I22

**Drop without confirmation**

Send paths to a receiver which never confirms the drop.

![I22 · Drop without confirmation](I22.png)

Offer to inspect the destination or start an explicit extraction. Never retry automatically. A sandboxed editor may have received a name without access. Close an empty editor without saving.

[Full resolution](I22.png) · [Chapter index](I.md)

## I23

**Large folder refused on hover**

Drag a folder into a receiver that requires usable paths before release on Wayland.

![I23 · Large folder refused on hover](I23.png)

Do not prewrite arbitrary large folders. An early list may require prepared regular files within the documented bound. On a refusal use Extract. Escape removes temporary hover copies.

[Full resolution](I23.png) · [Chapter index](I.md)

## I24

**Paste a Linux file list**

With archive focus, press Ctrl+V after copying files in another program.

![I24 · Paste a Linux file list](I24.png)

For a supported X11 or Xwayland file clipboard, consume text/uri-list even without a text flavor. Feed eligible files to [G01](G.md#g01) once. Plain text in the focused search field must never add files.

[Full resolution](I24.png) · [Chapter index](I.md)

## I25

**No cross-application file clipboard**

Copy a selected member on Wayland without an X server.

![I25 · No cross-application file clipboard](I25.png)

Keep the documented transfer between ArcForge windows. Report why other applications cannot paste files. Offer direct dragging or Extract. Keep text editing and text copy operational.

[Full resolution](I25.png) · [Chapter index](I.md)

## I26

**Request a different application**

Choose Other Application from [C17](C.md#c17).

![I26 · Request a different application](I26.png)

The desktop chooser owns selection. Cancel releases the unclaimed copy. Stop also cancels a pending portal request. On uncertain delivery, keep the copy available and report uncertainty in [I27](I.md#i27).

[Full resolution](I26.png) · [Chapter index](I.md)

## I27

**Application handoff uncertain**

The chooser closes without a reliable completion response after possible handoff.

![I27 · Application handoff uncertain](I27.png)

Do not open another app automatically or delete a copy a program may use. Preserve recoverability. Confirm the editor state before retrying.

[Full resolution](I27.png) · [Chapter index](I.md)

## I28

**Nested folder limit**

An explicit nested address requires a fifth level of mounted archive folders.

![I28 · Nested folder limit](I28.png)

Bound nested lookup to four levels and eight retained folders per mount. Offer normal in-app navigation without changing the mount. A real entry whose name ends with ! still wins.

[Full resolution](I28.png) · [Chapter index](I.md)

## I29

**Mounted source with omitted records**

An eligible archive has a link pointing outside its own tree.

![I29 · Mounted source with omitted records](I29.png)

Report the indexed and omitted counts. Omitted entries do not become traversable links. A successful mount is independent of Test and of the result of reading an individual file.

[Full resolution](I29.png) · [Chapter index](I.md)

## I30

**Mount ready but file manager missing**

A mount is available but the default file manager did not open.

![I30 · Mount ready but file manager missing](I30.png)

Retain the active mount. Copy its actual path or unmount it. Retrying Open Folder reuses the attachment. No reindexing or duplicate mounts.

[Full resolution](I30.png) · [Chapter index](I.md)

---

[H · Tools, formats and files on disk](H.md) · [J · Preferences, filters and presets](J.md) · [All chapters](README.md)
