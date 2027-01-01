# Decision: a Spotlight importer the user installs

Status: implemented for #104, 17 December 2026.

## Problem

A Spotlight search for a file should find the archive that holds it, as
BetterZip's importer does, without unpacking anything. The user must turn it
on deliberately, be able to turn it off, and no protected name may reach the
index.

## What macOS offers

- **A CFPlugIn importer**, a `.mdimporter` bundle. Spotlight loads it from
  `~/Library/Spotlight`, `/Library/Spotlight` and the
  `Contents/Library/Spotlight` folder of a registered application. BetterZip 6
  ships one in its app. It runs in `mdworker`, outside ArcForge.
- **A Core Spotlight import extension** (`CSImportExtension`, an `.appex`).
  Apple's documentation describes it for macOS, but developers report that
  macOS does not run third-party ones, and on macOS 27.2 the registered
  importer extensions are Apple's alone. It was not tried further.
- **macOS's own archive importer**, `/System/Library/Spotlight/Archives.mdimporter`.
  `mdimport -t -d3` on macOS 27.2 shows that it already sets the entry names of
  ZIP, TAR, TAR in gzip and CPIO archives as their text content. Spotlight used
  it for a ZIP even with BetterZip's importer claiming ZIP too.

## Decision

ArcForge ships a CFPlugIn importer, written in Rust over the core's bounded
preview listing ([crate README](../../crates/spotlight-macos/README.md)).

- **Opt-in.** The bundle sits in `Contents/PlugIns`, where Spotlight does not
  look. ArcForge → Install Spotlight Importer… copies it to
  `~/Library/Spotlight`, for the current user only and without an
  administrator's password, and asks Spotlight to index the existing archives
  of its types (`mdimport -r`). Remove Spotlight Importer… deletes only that
  copy, after a confirmation, and asks Spotlight to index those archives again
  with no importer, which takes their names out. An item ArcForge did not put
  there is left alone and reported.
- **Ask once Spotlight has caught up.** Spotlight loads a new importer, and
  lets go of a removed one, some time after the file changes: about 20 seconds
  in fresh macOS 15 and 26 VMs, minutes on a busy macOS 27.2 Mac. An archive
  indexed before that is read by the removed importer once more and keeps its
  names until it changes. So ArcForge reports the install or removal at once
  and starts a short `/bin/sh` process of its own, which waits until
  `mdimport -L` lists the new importer or no longer lists the removed one, for
  up to ten minutes, and only then runs `mdimport -r`. The process outlives
  ArcForge, so quitting it or moving it to the Trash right after Remove, as
  the uninstall steps do, still takes the names out; after a removal it uses a
  copy of the importer in the temporary folder, which it deletes. An update
  keeps the path, so the listing shows nothing; it waits 30 seconds. Nothing
  reports a failure of this later `mdimport -r`; the archive is then indexed
  again when it changes. BetterZip's way, an importer inside the app,
  would be active as soon as the app is opened, which #104 rules out.
- **Updates.** A newer ArcForge replaces an older importer of its own when it
  starts; a removed importer stays removed.
- **Only what macOS does not index.** The importer claims every type ArcForge
  opens except the six of macOS's importer, so it adds names for 7z, RAR,
  compressed TAR, single compressed files, XAR, packages, RPM and Debian
  packages, and never competes with the system for ZIP.
- **Names only.** The text is the entry paths, one per line. File contents are
  never indexed.
- **Protected archives give nothing.** An archive that needs a password for any
  entry gives no names, whether its names are encrypted or not. Names visible
  without a password could be indexed, but the archive's owner protected it,
  and an index is a copy that outlives the archive's own access rules; leaving
  them out is the narrower choice. No password is asked for or read.
- **Temporary copies give nothing.** ArcForge keeps temporary and recovery
  copies, decrypted ones among them, in temporary folders. macOS 27.3
  passed `/.resolve/<number>/private/var/folders/…` to the importer.
  Recognize the system folder behind this prefix before opening anything.
  Leave the reader's original path intact. A custom `TMPDIR` can differ
  between ArcForge and the importer. Skip the complete ArcForge session
  directory sequence there as well. This covers both numbered `copy-`
  folders for editors and `work-` folders for transfers.
- **Bounds.** 100,000 entries, 5 seconds and the preview's work limits per
  archive; at most 1 MiB of names. A damaged or unsupported archive, a panic or
  a timeout gives no names and does not stop `mdworker`.
- **Editions.** The free and paid direct downloads have it. The sandboxed App
  Store editions cannot write to `~/Library/Spotlight`, so they leave it out;
  an importer inside the app would be their only way, and it is not opt-in.

## What macOS keeps doing

Spotlight owns the index. When an archive changes, it is imported again and its
names follow; when it is deleted or moved out of the indexed folders, its entry
goes. After a removal the names stay until Spotlight has indexed each archive
again, which `mdimport -r` starts and which takes a while for many archives;
rebuilding the index (`sudo mdutil -E /`) clears them at once. Moving ArcForge
to the Trash does not remove an installed importer, which keeps working on its
own; the [uninstall steps](../install-macos.md#uninstall) list it.

## Evidence

On macOS 27.2.1 (arm64), with an ad hoc signed bundle in `~/Library/Spotlight`:
`mdimport -L` listed it within seconds; `mdimport -t -d3` returned the entry
paths of a `.7z` and a `.tar.xz` and none for a 7z with encrypted names;
`mdfind` found both archives by an inner file name that their own names do not
contain. `mdimport -r` after the install indexed archives that existed before
it. After the bundle was deleted, `mdimport -r` on another copy of it removed
the names from the index, although `mdimport -L` kept listing the deleted
importer for minutes. `scripts/macos_spotlight_check.py` repeats this with the
packaged app.

In fresh macOS 15.7.7 and 26.6.2 VMs (arm64), with indexing turned on, the
check passed: before the install only the ZIP was found, through macOS's own
importer; after it, 7z, RAR, TAR in xz and ZIP by an inner name; a large 7z
gave its names, and encrypted or damaged ones none; a changed archive was found
by its new name only and a deleted one was gone; after the removal only the ZIP
was found. Without the wait for the listing, the names stayed after the
removal for ten minutes on both. On macOS 15 a fresh VM once left a changed
archive out of the index for ten minutes after `mdimport -i`; the check asks
again once a minute.

The app itself, from the same package at `2f7d84976` in fresh macOS 15.7.7 and
26.6.2 VMs: Install Spotlight Importer… had the four archives found by an inner
name within 30 and 43 seconds. Then Remove Spotlight Importer…, ArcForge quit
and moved to the Trash at once: the reindex process went on alone, macOS 15
stopped listing the importer within 15 seconds and macOS 26 after about two
minutes, the names were gone and the temporary copy was deleted.

On macOS 27.3 (Apple silicon), the [Full direct package at
`3ad5e6a8d`](../../screenshots/macos-workspace/README.md#i17-and-i19-on-apple-silicon)
found the last of 20,001 short names in a 7z. The same members under a
longer folder name exceeded the background header budget. A separate
preview listing reported a source limit before returning any entry.
The [fixture checks](../release.md#spotlight-importer) also compared both
member sets and verified the explicit memory refusal. Spotlight returned
no names for the longer paths, damaged and encrypted archives or temporary
copies. Changing, deleting and removing the importer were checked against
the live index.
