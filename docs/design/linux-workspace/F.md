# F · Create archives

[Linux gallery](README.md) · [Compare commands](Commands.md) · [Acceptance tests](Acceptance.md) · [Credits](NOTICES.md)

Proposed interaction states. Choose an ID to jump to a step. Each step includes the trigger, expected result and continuation.

- [F01–F02](#f01) · Short form and GTK credentials
- [F03–F08](#f03) · All six assistant pages
- [F09–F13](#f09) · Reusable choices and verified publication
- [F14–F19](#f14) · Inputs, path bytes, encryption and RAR
- [F20–F24](#f20) · Batch output and opening the result
- [F25–F27](#f25) · KDE credentials, omissions and format limits

## F01

**Create from one page**

Open New Archive with four TIFFs from Projects. Use a session that already has a creation preset. Focus and select the whole proposed name.

![F01 · Create from one page](F01.png)

Enter creates with the displayed choices. The disclosure opens [F15](F.md#f15) in the same window. More options opens [F03](F.md#f03). Enable protection for [F02](F.md#f02). The folder starts beside the first input. Escape dismisses the draft.

[Full resolution](F01.png) · [Chapter index](F.md)

## F02

**Correct mismatched passwords in the GTK prompt**

Turn on Use password in [F01](F.md#f01). Choose Set password and enter two different values in the desktop prompt.

![F02 · Correct mismatched passwords in the GTK prompt](F02.png)

Keep OK disabled until both entries match. Reveal and Suggest belong to the desktop helper. No password text enters the workspace renderer. Cancel returns to the intact creation draft. [F25](F.md#f25) shows the KDE prompt.

[Full resolution](F02.png) · [Chapter index](F.md)

## F03

**Choose inputs in the full assistant**

Choose More options in [F01](F.md#f01). The same draft gains a list of steps and opens Files. Tab proceeds from the active page through the controls to the step list.

![F03 · Choose inputs in the full assistant](F03.png)

Move between steps using the sidebar arrows. Delete removes an input from this draft only. Next opens [F04](F.md#f04). Ctrl+Enter creates from any valid step. Fewer options keeps the same draft. Escape cancels.

[Full resolution](F03.png) · [Chapter index](F.md)

## F04

**Choose the purpose**

Press Enter on Files. Review the initial ZIP purpose or choose a saved preset.

![F04 · Choose the purpose](F04.png)

Each purpose supplies a suitable format. A manual choice enables the complete format list. Changing format updates the suffix and retains compatible choices. Describe dormant settings before creating. Next opens [F05](F.md#f05).

[Full resolution](F04.png) · [Chapter index](F.md)

## F05

**Review compression settings**

Choose Compression for ZIP and expand Advanced.

![F05 · Review compression settings](F05.png)

Snap to supported levels only. Keep write limits separate from compression. Changing the format replaces the advanced controls with that format’s settings. Next opens [F06](F.md#f06).

[Full resolution](F05.png) · [Chapter index](F.md)

## F06

**Protect file contents**

Choose A password for the files and complete the desktop prompt in [F02](F.md#f02) or [F25](F.md#f25).

![F06 · Protect file contents](F06.png)

ZIP leaves member names visible. Set or change the password only through the secure GTK, Qt or supported fallback prompt. Store credentials only with explicit consent and successful verification. Next opens [F07](F.md#f07).

[Full resolution](F06.png) · [Chapter index](F.md)

## F07

**Set a size for ZIP volumes**

Choose Several parts, set 25 MiB and select the native ZIP volume layout.

![F07 · Set a size for ZIP volumes](F07.png)

Show the maximum count and identify the .zip file that opens the set. Validate every part name. A single cut file uses different suffixes. One file removes the split from this plan. Next opens [F08](F.md#f08).

[Full resolution](F07.png) · [Chapter index](F.md)

## F08

**Review the destination and consequences**

Open Save to see the proposed name, destination, archive count and summary.

![F08 · Review the destination and consequences](F08.png)

Enter creates. Save as preset opens [F09](F.md#f09) without writing an archive. Fewer options returns to [F10](F.md#f10) with all choices intact. Changing a recognised suffix updates the format across the assistant.

[Full resolution](F08.png) · [Chapter index](F.md)

## F09

**Save settings without a password**

Choose Save as preset from [F08](F.md#f08). Enter Print Delivery.

![F09 · Save settings without a password](F09.png)

Enter saves the reusable settings and returns to [F08](F.md#f08). Do not copy secret values or live inputs into the preset. The next use asks for a password in the desktop prompt. Cancel leaves the draft unchanged.

[Full resolution](F09.png) · [Chapter index](F.md)

## F10

**Preserve advanced choices in one page**

Choose Fewer options on the Save step. The short form still owns the same four inputs, password and volume settings.

![F10 · Preserve advanced choices in one page](F10.png)

Announce the summary change once to Orca via AccessKit and AT-SPI. Show jumps to Parts. Create checks the complete plan, including settings hidden by the short form. A taken name opens [F11](F.md#f11).

[Full resolution](F10.png) · [Chapter index](F.md)

## F11

**Reserve names for the entire set**

Choose Create when Alpine prints.zip already exists in Projects.

![F11 · Reserve names for the entire set](F11.png)

Use free name selects a new stem for every part. Never overwrite an existing archive. Cancel returns to the name field with the original text selected. Recheck all part paths before writing.

[Full resolution](F11.png) · [Chapter index](F.md)

## F12

**Write and verify before publication**

Choose Use free name in [F11](F.md#f11). The assistant closes. The original workspace remains open during verification.

![F12 · Write and verify before publication](F12.png)

Stop before publication discards the temporary set. After verification, publish the parts together and start opening the new archive. Opening can be cancelled separately in [F22](F.md#f22).

[Full resolution](F12.png) · [Chapter index](F.md)

## F13

**Keep the completed set after Cancel**

Cancel only the opening of a newly published split ZIP in [F22](F.md#f22).

![F13 · Keep the completed set after Cancel](F13.png)

Show in Folder reveals the opening file and its companion volume. Close restores the original workspace. Activity records successful creation. Cancelling opening skips the follow-up actions and keeps all source files.

[Full resolution](F13.png) · [Chapter index](F.md)

## F14

**Start without files**

Press Ctrl+N with no file inputs. Expand the input disclosure automatically.

![F14 · Start without files](F14.png)

Drop files here or choose Add Files or Add folders. After the first input, propose the destination beside it. Start empty offers the eligible empty-archive route. Do not start a normal pack with an empty list.

[Full resolution](F14.png) · [Chapter index](F.md)

## F15

**Expand inputs in the short form**

Click the count in [F01](F.md#f01). Keep the window in its one-page form.

![F15 · Expand inputs in the short form](F15.png)

Allow adding, dropping and removing files directly. Collapse the disclosure to recover the compact summary. More options opens the same inputs in [F03](F.md#f03). Preserve names and the chosen folder.

[Full resolution](F15.png) · [Chapter index](F.md)

## F16

**Explain an unreadable input**

Add a fifth TIFF without read permission and open Left out on the Files page.

![F16 · Explain an unreadable input](F16.png)

Explain each omitted input. Create anyway writes only the four readable files. Remove affects only the plan. If an input fails later while reading, return here with the draft and reason. Retain the omitted file on disk.

[Full resolution](F16.png) · [Chapter index](F.md)

## F17

**Keep Linux filenames distinct**

Add a case-sensitive folder and one file whose basename contains a non-UTF-8 byte. Review the proposed ZIP output.

![F17 · Keep Linux filenames distinct](F17.png)

Preserve raw byte names in newly created ZIP or TAR archives. Do not feed the escaped display text back into file operations. In text-only formats disclose every conversion. Keep both case variants where supported and explain possible renaming on other filesystems. Adding to an existing archive has separate restrictions.

[Full resolution](F17.png) · [Chapter index](F.md)

## F18

**Handle a format that cannot encrypt**

After entering a ZIP password choose TAR with Zstandard in Purpose. Open Protection.

![F18 · Handle a format that cannot encrypt](F18.png)

Name the incompatible setting and offer an explicit return to an eligible format. Preserve the existing choice if the user switches back. A preset that requires protection must never silently create an unprotected archive.

[Full resolution](F18.png) · [Chapter index](F.md)

## F19

**Add recovery information to a RAR set**

Choose A backup that can be repaired and open the Parts step. Use 25 MiB parts.

![F19 · Add recovery information to a RAR set](F19.png)

The purpose proposes five percent recovery data. Optional spare volumes require separate space and validation. Resolve all names as a set. Unsupported formats disclose their limitation instead of faking recovery data.

[Full resolution](F19.png) · [Chapter index](F.md)

## F20

**Create one archive for each item**

Choose One archive for each item on Save. In this example select plain ZIP, one volume per item and no password.

![F20 · Create one archive for each item](F20.png)

Preflight all generated names before the first write. One confirmation resolves every collision in [F21](F.md#f21). If a custom name pattern duplicates paths, explain the error and offer normal names. Keep the original document open.

[Full resolution](F20.png) · [Chapter index](F.md)

## F21

**Resolve several taken names together**

Create from [F20](F.md#f20) when two of the proposed archive names are already in use.

![F21 · Resolve several taken names together](F21.png)

Use free names applies both suggestions at once. Cancel writes nothing and returns to Save. A single final report in [F24](F.md#f24) names each created archive. Do not open a window for every output.

[Full resolution](F21.png) · [Chapter index](F.md)

## F22

**Open after the complete set is saved**

After [F12](F.md#f12) the new ZIP volumes have been published. The original workspace remains visible during the automatic open.

![F22 · Open after the complete set is saved](F22.png)

Show an indeterminate opening state. Cancel now affects only opening and leads to [F13](F.md#f13). Success displays [F23](F.md#f23) with a clean history. On open failure, reveal the verified output and report the reason separately from the creation result.

[Full resolution](F22.png) · [Chapter index](F.md)

## F23

**Show the newly created archive**

Allow [F22](F.md#f22) to finish. Open the .zip file of the new set.

![F23 · Show the newly created archive](F23.png)

Select no row automatically. The new document has a clean undo history. Disclose the companion volume in Info. Opening must never modify the original inputs or the previously open archive.

[Full resolution](F23.png) · [Chapter index](F.md)

## F24

**Finish a batch without replacing the document**

Confirm Use free names in [F21](F.md#f21). All four ZIP archives pass verification.

![F24 · Finish a batch without replacing the document](F24.png)

Show in Folder reveals the resulting set. Done returns to the original document and selection. Partial failure names both the completed archives and the inputs that still need attention.

[Full resolution](F24.png) · [Chapter index](F.md)

## F25

**Enter a password with the KDE companion**

In a Plasma session with the KDE companion available, choose Set password from Protection.

![F25 · Enter a password with the KDE companion](F25.png)

The desktop new-password dialog owns both fields, the strength indication and the optional remember choice. KDE has no Suggest button. OK returns just the decision to [F06](F.md#f06). A cancelled prompt cannot empty an already valid password. If supported secure helpers are unavailable, keep the draft and explain the limitation.

[Full resolution](F25.png) · [Chapter index](F.md)

## F26

**Distinguish created output from omitted inputs**

Create a TAR of session logs. One input changes twice during reading and another disappears.

![F26 · Distinguish created output from omitted inputs](F26.png)

Report the actual contents of the resulting archive. Distinguish files observed with changed contents from files left out. Preserve omitted sources and suppress unsafe removal. Show in Folder reveals the retained output. Retrying creates a fresh plan from current inputs.

[Full resolution](F26.png) · [Chapter index](F.md)

## F27

**Detect a format and filesystem mismatch before writing**

Choose multipart WIM output on a FAT32 drive. The assembled WIM must exceed its single-file limit in this example.

![F27 · Detect a format and filesystem mismatch before writing](F27.png)

Check the temporary whole file as well as each part. A smaller part size cannot fix this limit. Choose a suitable volume or revisit the format without dropping the inputs. Recheck actual capacity on the newly selected volume.

[Full resolution](F27.png) · [Chapter index](F.md)

---

[E · Activity, cancellation and reports](E.md) · [G · Edit, save and recover](G.md) · [All chapters](README.md)
