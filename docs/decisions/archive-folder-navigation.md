# Browsing an archive as a folder in Finder or Explorer

Decision for [#644](https://github.com/stokaro/arcforge/issues/644), December 16, 2026.

**Defer both integrations.** No archive types gain a folder provider. Keep
the [Quick Look and Explorer previews](native-preview-hosts.md) read-only.
Use ArcForge to browse a complete archive or extract files to a location
that an Open dialog can use. This decision adds no installer registration,
domain, shell verb, background service or default file association.

The distinction matters when ArcForge is closed. A preview can give back
its file handle at the end of one request. A folder must still resolve
yesterday's file identifier from another process after an archive has
been replaced. Finder may already have local bytes. A Windows client
may require a file path even for an item that Explorer can display.
Neither host gives the preview extension that contract.

## What the two hosts provide

| Host | Entry point worth testing | Reason to defer |
| --- | --- | --- |
| Finder | An optional [replicated File Provider](https://developer.apple.com/documentation/fileprovider/replicated-file-provider-extension) with a root for explicitly added archives. Finder can enumerate items and [request a particular version](https://developer.apple.com/documentation/fileprovider/nsfileproviderreplicatedextension/fetchcontents(for:version:request:completionhandler:)). | The system manages local replicas. A provider budget can bound work and scratch space but cannot promise immediate eviction of every materialized file. We have no native evidence for revoking the source grant with a file pinned or open, or for removal with unsynced local data. |
| Explorer | An opt-in [namespace junction](https://learn.microsoft.com/en-us/windows/win32/shell/nse-junction) under This PC, with an [IShellFolder2 implementation](https://learn.microsoft.com/en-us/windows/win32/shell/nse-works) and a [system folder view](https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shcreateshellfolderview). | A namespace item can supply a [virtual file for copying](https://learn.microsoft.com/en-us/windows/win32/shell/clipboard). A [Common Item Dialog](https://learn.microsoft.com/en-us/windows/win32/shell/common-file-dialog) with `FOS_FORCEFILESYSTEM` requires filesystem items. Such clients still need Extract. A non-default root also requires a separate way to choose the archive. |

The extension switch in the BetterZip 6 comparison recorded in #644
establishes that a File Provider can be optional. It tells us nothing
about how that provider stores, updates or deletes a member. On Windows,
the [existing Explorer checks](../../screenshots/native-archive-preview/windows/README.md)
observed `CompressedFolder` for ZIP and `ArchiveFolder` for several other
formats on both processors. Those checks exercised the preview handler
in a low-integrity `prevhost.exe`. They did not exercise a namespace DLL.

## Conditions for another experiment

The following are proposed bounds for a disposable prototype. No change
to the current preview or user-initiated extraction limits is implied.

### Which files would appear

Start with one explicitly selected, local, single-volume ZIP or ZIP64
containing ordinary directories and stored or Deflate files. Require a
complete central directory, unambiguous resolved names and a supported
read path for every item. Reject the entire tree on encryption, links,
special files, invalid components, ambiguous file/directory paths,
duplicate names or collisions after the destination's normalization and
case rules. A member that is itself an archive remains an ordinary file.
Show the reason and offer to open the original in ArcForge. Never
present a partial folder as a complete one.

Use a domain-local archive ID, a source generation and the record ID
for member identity. Derive directory IDs from the validated tree in
that generation. Keep the display name out of the identity. Give each
directory an enumeration cursor tied to its generation. No path in an
untrusted archive grants access to a local destination.

### Work per generation and per request

1. Index metadata in a worker. Apply the [preview bounds](native-preview-hosts.md#budgets)
   of 100,000 records, 32 MiB each for directory and retained metadata,
   256 MiB read and 15 seconds. The tree gets 110,000 nodes, depth 128,
   64 MiB of text and five seconds. Pages enumerate at most 256 items.
   Browsing, selecting and reading attributes do not extract payloads.
2. On a content request, reserve the declared unpacked size before
   starting. Allow at most 128 MiB per file, 256 MiB of archive reads
   and 30 seconds per request, two simultaneous writers and 512 MiB of
   staging including partial and unclaimed files across **all** archives
   for that user. A single owner must account for both cached and
   in-flight bytes across processes. Coalesce identical version requests.
   Refuse more work when space cannot be reclaimed. These bounds cover
   ArcForge-owned storage, excluding the OS replica and copies a user took.
3. Use the [core extraction checks](../architecture.md#extraction-placement-and-partial-outcomes)
   to stream into a fresh private staging file. Enforce actual byte and
   time limits during the read. Check the complete size, CRC and source
   generation before handing off any bytes. Do not restore executable
   permissions, extended attributes or links. Preserve applicable
   quarantine information. For Finder return a completed file to the
   provider. For Explorer give the receiver a stream over verified
   bytes with a separate descriptor for each file.
4. Cancel at the next bounded read when the last consumer cancels, the
   deadline expires, the source changes or access ends. Discard partial
   results. Release reservations only after cleanup or ownership transfer.
   Track open streams until release. On restart sweep only expired,
   unreferenced private staging. Never delete a copy a user saved elsewhere.

### Replacement, edits and permissions

Bind the generation to the open source's file identity, length, change
stamp and directory snapshot. Recheck the open handle and current path
before and after each read. Treat filesystem notifications as hints and verify freshness
independently. If identity is uncertain, a bookmark is
stale, or the path now points to a different file, invalidate the entire
generation. Cancel old jobs and reject old IDs and cursors. Do not bind a
stale request to a matching name in the replacement. Notify Finder through
[enumerator changes](https://developer.apple.com/documentation/fileprovider/tracking-your-file-provider-s-changes)
and Explorer through a folder change notification. Rebuild under a new
generation only with a valid grant. Files already copied out stay with the
recipient.

Expose only read, enumerate and copy-out capabilities. On macOS restrict
[item capabilities](https://developer.apple.com/documentation/fileprovider/nsfileprovideritemcapabilities)
and refuse create, modify and delete requests even when called directly.
On Windows omit rename, move, link, delete and write flags, decline drop
targets and refuse writable bindings. Never advertise a filesystem path
for a virtual item. No save-back, implicit edit session or write to the
source is part of this design. If the OS retains a local change, surface
it for recovery before removal.

### Activation and removal

- **macOS.** Opt in from the containing app, select a source with a
  system panel and verify read access from the sandboxed extension itself
  before publishing a domain. A grant held by the app alone is insufficient.
  Keep bookmarks in private, authorized shared storage. On disable, stop
  enumeration, revoke future reads, drain work and request
  [domain removal](https://developer.apple.com/documentation/fileprovider/nsfileprovidermanager/remove(_:mode:completionhandler:)).
  Preserve user changes and report a failed removal. Only after confirmed
  removal clear that domain's bookmarks and private cache. Test both a
  disabled extension and a removed app with files open.
- **Windows.** Offer a separate per-user root with its own CLSID and
  explicit Add Archive command. Never register the junction against
  `.zip`, replace `CompressedFolder`, change `UserChoice` or take the
  default verb. Run parsing and extraction out of Explorer's process.
  Keep low-integrity preview requests separate. Never pass a more
  privileged process an arbitrary source or output path from the preview
  host. On opt-out or uninstall, stop new bindings, drain streams, remove
  only the component's own registrations and cache, and notify Explorer.
  Verify other handlers and the user's associations before and after.

Reconsider implementation for Finder after a signed sandbox trial demonstrates
the grant and eviction lifecycle. For Explorer require a Windows trial of
copy-out alongside the stock handler. Include
replacement at the same path during a read, revocation, crashes at the
budget boundary, removal with an open file, and Open dialogs with and
without a filesystem requirement. Make a separate implementation decision for each
platform after those checks.
