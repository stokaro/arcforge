# L · Desktop and filesystem failures

[Linux gallery](README.md) · [Compare commands](Commands.md) · [Acceptance tests](Acceptance.md) · [Credits](NOTICES.md)

> These are expected outcomes for integration tests, including proposed diagnostics. A missing capability, cancellation, lost service and unconfirmed delivery are different states.

Proposed interaction states. Choose an ID to jump to a step. Each step includes the trigger, expected result and continuation.

- [L01–L04](#l01) · Portal, fallback, cancellation and failure
- [L05–L10](#l05) · Typed Save, lost service, grants and window ownership
- [L11–L15](#l11) · Disconnection, permissions, quotas and filename bytes
- [L16–L20](#l16) · Style changes, missing services and renderer fallback

## L01

**Open with a desktop portal**

Press Ctrl+O on the active archive. A chooser request is outstanding.

![L01 · Open with a desktop portal](L01.png)

Keep the owner and parent handle alive. Disable a repeated invocation for this request. A quick response goes straight to the chooser. A transport failure can lead to [L02](L.md#l02). The owner remains responsive.

[Full resolution](L01.png) · [Chapter index](L.md)

## L02

**Owned fallback chooser**

The desktop could not start a portal request. The packaged GTK helper is available.

![L02 · Owned fallback chooser](L02.png)

Show one attached system chooser where the compositor supports it. Accept a valid local path. On cancellation restore [L03](L.md#l03). A terminal portal reply must never open the helper a second time.

[Full resolution](L02.png) · [Chapter index](L.md)

## L03

**Cancel and restore focus**

Dismiss the chooser in [A05](A.md#a05) or [L02](L.md#l02) without choosing a file.

![L03 · Cancel and restore focus](L03.png)

Leave the selected row, archive, scroll and pending history unchanged. No fallback, second chooser, error dialog or new history entry. Escape and a closed parent are terminal results.

[Full resolution](L03.png) · [Chapter index](L.md)

## L04

**Both chooser routes fail**

The desktop portal is unavailable and the packaged chooser cannot open.

![L04 · Both chooser routes fail](L04.png)

Keep the document usable. Offer Open by Path if supported and explain the actual failure in Desktop Setup. Startup paths and the CLI stay usable. Never assume a user cancelled because the helper failed.

[Full resolution](L04.png) · [Chapter index](L.md)

## L05

**Save with an explicit file type**

Open the typed Save dialog from New Archive on a Plasma session after login.

![L05 · Save with an explicit file type](L05.png)

Start the portal on demand. Retain the selected writer, folder and name on a valid response. Dismissing reopens the existing draft. Let the desktop own its controls and button order.

[Full resolution](L05.png) · [Chapter index](L.md)

## L06

**Unreadable Save response**

The portal answered a typed Save request without a usable result.

![L06 · Unreadable Save response](L06.png)

Treat the reply as final. Return to the draft with the inputs and options intact. Retry only on an explicit new request. Write nothing without a validated target.

[Full resolution](L06.png) · [Chapter index](L.md)

## L07

**Desktop restart during a request**

The session bus disappears while the program is waiting for a desktop service.

![L07 · Desktop restart during a request](L07.png)

Retire the old request and its response subscription. Reestablish the connection on a fresh action. A late reply cannot reach another owner. Core browsing and explicit extraction to already authorized locations continue.

[Full resolution](L07.png) · [Chapter index](L.md)

## L08

**A folder grant no longer works**

An extraction preset points at a document-portal folder from a prior session.

![L08 · A folder grant no longer works](L08.png)

Reacquire access narrowly from a folder chooser, preserve non-path options, then rebuild the plan. Cancelling leaves the preset untouched. Do not retain or infer an unrelated host path.

[Full resolution](L08.png) · [Chapter index](L.md)

## L09

**Open with a non-local URL**

A launcher supplies a network location without a usable local mapping.

![L09 · Open with a non-local URL](L09.png)

Use a legitimate local mapping when the desktop provides one. Otherwise explain how to choose a local copy. Do not treat URI text as a local filename or silently download it.

[Full resolution](L09.png) · [Chapter index](L.md)

## L10

**Return from a portal after a document switch**

Start a chooser for Field notes.zip. Activate another archive before the answer.

![L10 · Return from a portal after a document switch](L10.png)

Resolve to the initiating window and original draft. If the owner was destroyed or the revision is stale, do not apply the result. Never redirect the answer to the new key window.

[Full resolution](L10.png) · [Chapter index](L.md)

## L11

**External volume removed**

Unplug a removable destination during extraction after one completed write.

![L11 · External volume removed](L11.png)

Stop additional writes to the old mount point. Do not continue in an empty host directory with the same name. Report what is known, refresh volume identity and ask before retrying.

[Full resolution](L11.png) · [Chapter index](L.md)

## L12

**Read-only destination**

Choose a folder on a read-only filesystem.

![L12 · Read-only destination](L12.png)

Block execution before the first write. Return to the folder chooser with the exact source identities and effective options. Keep a read-only source browsable and allow Save As elsewhere.

[Full resolution](L12.png) · [Chapter index](L.md)

## L13

**Quota exceeded during publication**

The filesystem reports a quota failure despite usable disk capacity.

![L13 · Quota exceeded during publication](L13.png)

Separate a user quota from insufficient free space. Retain the original archive, clean uncommitted output, keep staged work, and offer a deliberate Save As. Never report success after a failed final flush.

[Full resolution](L13.png) · [Chapter index](L.md)

## L14

**Unavailable path representation**

Open a directory containing two archive names which render alike when decoded lossily.

![L14 · Unavailable path representation](L14.png)

Escape native bytes unambiguously for display. Keep the underlying path independent. Pass it unchanged to Open, Rename and the launcher unless the user explicitly edits it. Never send the display escape as the original path.

[Full resolution](L14.png) · [Chapter index](L.md)

## L15

**Normalization and case depend on the target**

Review two names on a volume whose folding rules are unknown.

![L15 · Normalization and case depend on the target](L15.png)

Compare safely on the destination. Never conflate archive identity and output identity. Offer Keep Both or Skip and recheck when changing the destination. See [D10](D.md#d10) for confirmed case-sensitive storage.

[Full resolution](L15.png) · [Chapter index](L.md)

## L16

**Settings portal changed appearance**

Switch the desktop to Dark while following system style.

![L16 · Settings portal changed appearance](L16.png)

Recompute colors and icons without mutating document state. Manual Light or Dark wins over system changes. Fall back to a legible palette when the setting is unavailable.

[Full resolution](L16.png) · [Chapter index](L.md)

## L17

**Missing theme icon**

Resolve the MIME type for a file with no matching installed theme icon.

![L17 · Missing theme icon](L17.png)

Use the generic bundled glyph without changing type or handler. A failed icon lookup must never block the UI thread, start a process per row or replace the selection.

[Full resolution](L17.png) · [Chapter index](L.md)

## L18

**No notification service**

Complete an extraction with notifications enabled but the host does not deliver them.

![L18 · No notification service](L18.png)

Finish the job once and retain the result in Activity. Avoid treating notification delivery as an operation failure. No repeated prompts or duplicate extraction.

[Full resolution](L18.png) · [Chapter index](L.md)

## L19

**Show in Folder without item selection**

Use Show in Folder when FileManager1 is unavailable.

![L19 · Show in Folder without item selection](L19.png)

Open the containing directory through the supported fallback if possible. Report a directory open rather than promising a selected file. With no handler offer a copyable local path.

[Full resolution](L19.png) · [Chapter index](L.md)

## L20

**Unavailable renderer for verified bytes**

An optional document renderer cannot start.

![L20 · Unavailable renderer for verified bytes](L20.png)

Keep the payload accessible through Text or Hex when eligible. Preserve explicit Open With and extraction. Never treat a decoder limitation as archive corruption or launch an external app as a side effect of selection.

[Full resolution](L20.png) · [Chapter index](L.md)

---

[K · Help, diagnostics and setup](K.md) · [M · Adaptive layout, keyboard and accessibility](M.md) · [All chapters](README.md)
