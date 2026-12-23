# A KIO worker for archives in Dolphin

Decision for [#903](https://github.com/stokaro/arcforge/issues/903), December 23, 2026.

**ArcForge ships no KIO worker.** Dolphin keeps two ways into an archive: its
own archive folders, and **Open as Folder with ArcForge** in the context menu.
ArcForge changes no Dolphin setting and does not become the default program
for a type.

## What was compared

Dolphin has the setting **Browse compressed files as folders**, which is off
by default. With it, a double-click goes into a ZIP, 7z or TAR in the same
window. KDE's own worker reads the archive. The table compares this with
**Open as Folder with ArcForge**, which mounts the archive and opens the
folder in a new window.

| | Dolphin, setting on | Open as Folder with ArcForge |
| --- | --- | --- |
| Same window, **Back** returns to the folder with the archive | yes | no, a new window |
| ZIP with Deflate, 7z, TAR with Zstandard | opens | opens |
| ZIP with LZMA | shows the names, no file opens or copies | opens |
| ZIP with a password | shows the names, no file opens, no question | asks whether to unlock it |
| RAR | opens the default program | opens in ArcForge, not as a folder |
| Open a file in Mousepad | yes, from a kio-fuse folder | yes, marked as read-only |
| Paste a file into another Dolphin window | yes | yes |
| Paste a file into a program without KDE's libraries (`gio copy`) | no, it gets a `zip:` address | yes, it gets a file |
| TAR.ZST of 1.1 GiB until the folder shows | less than 3 s | 1.4 s, with Stop |
| Open the first file of it | 1.8 s | 0.3 s |

With the setting off, a double-click opens the default program for all six
archives.

![Notes.txt from Project.zip in Mousepad, with Dolphin inside the archive behind it](../../screenshots/linux-archive-folder/24-dolphin-in-place.png)

![Dolphin cannot copy Notes.txt from a ZIP with LZMA and asks to retry](../../screenshots/linux-archive-folder/25-dolphin-in-place-lzma.png)

![The same Notes.txt opened from ArcForge's folder, with Read Only in the title](../../screenshots/linux-archive-folder/26-dolphin-arcforge-folder.png)

Versions: Dolphin, kio-extras and Ark 26.08.1, KIO and KArchive 6.29.0,
kio-fuse 5.1.1 and FUSE 3.18.3 on Ubuntu 26.10 ARM64, Openbox and Xvfb at
1280 × 800 and 1×. The [observations](../../research/linux-archive-folder/dolphin/observations.jsonl)
come from [compare.sh](../../research/linux-archive-folder/dolphin/compare.sh)
with an optimized build of ArcForge. For Dolphin's own folders the script
sees only the new address in the title. The picture it takes 3 seconds later
shows the files.

## Why no worker

The one advantage of Dolphin's own way is the same window with **Back**. Our
worker could offer it for almost no archive:

- `afc mount` serves 12 file types. The worker of kio-extras already claims 8
  of them, among them ZIP, 7z and TAR with gzip, XZ or Zstandard
  ([archive.json](https://invent.kde.org/network/kio-extras/-/blob/v26.08.1/archive/archive.json)).
  When two workers claim a type, [the order of a hash table](../../research/linux-archive-folder/README.md#kio-and-dolphin)
  decides. Users could get either one, and it could change after an update.
- Four types are free: TAR with bzip2, Brotli, lzip and compress. They do not
  justify a package of their own.
- RAR and the disc and package formats cannot be mounted yet.
- Only users who turned the setting on would see the worker.

The cost does not depend on the number of types. KIO loads a worker as a C++
plugin into its own process and cannot start a separate program. The plugin
has to be built against the KDE Frameworks of each distribution. The one DEB
and RPM of ArcForge could not contain it.

## What a worker would look like

This is the smallest version, for whoever takes it up again.

- **Package.** A separate source package `arcforge-kio`, built by the
  distribution or for one release of it. ArcForge neither requires nor
  recommends it.
- **License.** The plugin links KIO, which is LGPL. It contains no code of
  ArcForge and starts `afc` as a program. The core stays MIT.
- **Code.** A subclass of [`KIO::ForwardingWorkerBase`](https://api.kde.org/kio-forwardingworkerbase.html).
  Its `rewriteUrl` turns `arcforge:/home/me/a.zip/Docs/Plan.txt` into the path
  in the mounted folder. KIO's `file` worker does everything else.
- **Interface.** One command, `afc mount --json -- ARCHIVE`. The plugin reads
  [one line](../automation.md#read-an-archive-as-a-folder-on-linux) and uses
  `path` and `metadata_revision`. It passes no password and no options. For
  an archive that needs a password it reports "Open it in ArcForge".
- **Cancellation.** The plugin asks `wasKilled()` while it waits for the line.
  On Stop, or when KIO ends the worker, it closes the helper with SIGTERM.
  `afc` removes its folder then.
- **Missing or old helper.** If `afc` is not installed, or if `schema_version`
  is unknown, the plugin answers with `KIO::ERR_CANNOT_LAUNCH_PROCESS` and
  the name of the package. Dolphin shows the text and stays in its folder.
- **Types.** Only types that no other installed worker claims.

## When to decide again

Run `compare.sh` against a new Dolphin and reconsider when one of these is
true:

1. The setting is on in a new profile: with an empty configuration folder, a
   double-click on a ZIP shows `zip:` in the location bar.
2. KIO can run a worker that is not a plugin, or lets the user choose between
   two workers for one type.
3. The worker of kio-extras no longer claims ZIP, 7z or TAR.
4. `afc mount` serves RAR. It is the most common type that Dolphin cannot
   enter at all, and no worker of KDE claims it.

## The default program

Installing ArcForge does not make it the default program where the desktop
names one. Plasma's own list names Ark for the archives above, and Ark opened
them on a double-click also with ArcForge installed. In a session without any
list, KDE chooses between the installed programs by itself. `InitialPreference`
in a desktop file no longer has an effect there, so ArcForge does not set it.
