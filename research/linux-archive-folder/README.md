# Opening an archive as a folder in Linux file managers

Research for [#881](https://github.com/stokaro/arcforge/issues/881), the Linux
part of the "archive as a folder" work. The macOS study is
[#879](https://github.com/stokaro/arcforge/issues/879) and Windows is
[#880](https://github.com/stokaro/arcforge/issues/880). Nothing here is part of
a release. The prototype is on the branch
[`probe/linux-archive-folder`](https://github.com/stokaro/arcforge/tree/probe/linux-archive-folder/research/linux-archive-folder/mount),
which is not merged.

Sources were read on 2026-12-19. Measurements and screenshots were taken the
same day in the lab described under [Reproduce](#reproduce).

**Implementation update.** The [foreground CLI command](../../docs/automation.md#read-an-archive-as-a-folder-on-linux)
uses the shared folder index and checked readers. Run the
[kernel replay](../../docs/development.md#linux-archive-folders) against
the CLI. The prototype measurements below still describe the research
branch. [Open as Folder](../../screenshots/linux-archive-folder/README.md)
now opens the mounted folder in the file manager. Password entry for
mounts remains separate work.

## Desktop and reader verification

On December 21, 2026 the [replay](https://github.com/stokaro/arcforge/blob/a1c2eb890229d0157ce1becd2d30d68d8b73a5d1/.github/workflows/probe-open-folder-linux.yml)
ran on Ubuntu 24.04.5 [x86_64](https://github.com/stokaro/arcforge/actions/runs/50748786113/job/156600659308)
and [ARM64](https://github.com/stokaro/arcforge/actions/runs/50748786113/job/156600659074). GNOME Files 46.4 opened
the requested URI under X11. The second Open With command opened the
other ZIP while the first was still open. The
[AppImage test](../../docs/release.md#linux-development-appimage) also
read a file after the launcher exited on both machines.

The [optional stress test](../../scripts/verify_linux_archive_mount.py)
used a debug CLI. A 100,000-entry ZIP was ready after 2.45 seconds
on x86_64 and 3.84 seconds on ARM64. These are individual observations.
Two concurrent walks returned every name and 128 reads matched the fixture.
A reader killed with an open file and directory did not prevent idle
unmount. A normal unmount with an open file failed and the file stayed
readable. The second mount was unaffected. The replay also checked
replacement, cancellation, names outside the root and links.

## CLI verification

On December 20, 2026 the [command and test](https://github.com/stokaro/arcforge/tree/bb5291b6c581e44ccbff975d5cdf511c0b4302e3)
ran as an ordinary user on Ubuntu 24.04
[AMD64](https://github.com/stokaro/arcforge/actions/runs/50664242884/job/156333658286)
and [ARM64](https://github.com/stokaro/arcforge/actions/runs/50664242884/job/156333657623).
The [test branch](https://github.com/stokaro/arcforge/tree/504367199ddb03c212edd651dcf77f5c42e2115c)
added only the workflow. Both machines reported Linux 7.0.0-1020-azure
and fusermount3 3.14.0. They built the debug CLI from the lockfile.

- ZIP listed 1,200 children in one directory and returned the expected
  bytes to six concurrent workers reading stored and Deflate files.
  Creation, deletion and writing failed. The ZIP stayed byte-identical.
- TAR and TAR.GZ returned both internal links' contents, omitted the
  link outside the tree and detached on `fusermount3 -u`. A 7z listed an
  encrypted file but refused its contents. An unencrypted file opened.
- An open file held the mount past its idle time. Replacing the archive
  with a byte-identical copy invalidated the old handle. Replacement
  and Ctrl+C each preserved their own exit status and diagnostic with
  a busy viewer. A repeated Ctrl+C also detached the mount. We checked
  the mount point and the private temporary tree after each case.

The [first run](https://github.com/stokaro/arcforge/actions/runs/50663780397)
failed when the test closed a reader after the server had exited. The
repeat tested the last successful read, loss of access after exit and
close separately. Both machines returned `ENOTCONN` on that last close.
The verifier accepts it only at close after confirmed exit. No file
manager or graphical desktop participated in these tests.

### Release packages and mounted ZIP reads

We built [the release bundles](https://github.com/stokaro/arcforge/tree/cef5de47e00c10da58a2e8b1ff7fdb014c8ef0dd)
from [38712098b](https://github.com/stokaro/arcforge/commit/38712098bb23e955da5352c08cd704140ce49c56)
plus the test workflow. Both Ubuntu 24.04 jobs checked DEB installation,
upgrade and removal. They installed the package again without recommended
dependencies, compared the installed `afc` byte for byte with the portable
copy and ran the kernel test above using the installed command as an
ordinary user. Both detached the mounts before removing ArcForge.

| Host | DEB and kernel test | RPM on Fedora 44 | Mounted ZIP test | Raw readings |
| --- | --- | --- | --- | --- |
| x86-64 | [DEB](https://github.com/stokaro/arcforge/actions/runs/50665354405/job/156337174442) | [RPM](https://github.com/stokaro/arcforge/actions/runs/50666851811/job/156341820902) | [ZIP](https://github.com/stokaro/arcforge/actions/runs/50666725727/job/156341433780) | [JSON](cli-x86_64.json) |
| ARM64 | [DEB](https://github.com/stokaro/arcforge/actions/runs/50665354405/job/156337174763) | [RPM](https://github.com/stokaro/arcforge/actions/runs/50666851811/job/156341820417) | [ZIP](https://github.com/stokaro/arcforge/actions/runs/50666725727/job/156341433381) | [JSON](cli-aarch64.json) |

Fedora 44 containers used the same bundles to build RPMs and test their
dependencies, installation, upgrade and removal. The first attempt
stopped before packaging. The build host lacked Cargo, which `xtask`
uses to locate the workspace. The repeat added Cargo to the test image,
kept the same source revision and installed without weak dependencies.
The RPM checks cover package integration and `afc mount --help`. The
mounts themselves ran on the Ubuntu hosts.

Run [read_mounted.py](read_mounted.py) as a regular user with Python 3.11
or later, `/dev/fuse` and `fusermount3`. Use a release CLI and an unused
result path. The [test revision](https://github.com/stokaro/arcforge/tree/c083f8639c9997feec1255d2edc982d7b2b57c85)
used the portable bundles above, Linux 7.0.0-1020-azure and Python 3.12.3.

```sh
python3 -IBu research/linux-archive-folder/read_mounted.py /usr/bin/afc result.json
```

Each ZIP contains a single directory of 136-byte Deflate files. The
larger archive needs ZIP64. The test alternates the order of the two
sizes across five fresh mounts each. The table shows medians across the
five mounts in milliseconds. Ready includes process launch, indexing and
the first ready message. The first open reads the last file. The script
then reopens it 100 times, lists the directory with `os.listdir` and
reads 128 distinct other files. The two pairs report the median and
95th percentile within a mount, including opening and closing the file.

| Host | Files | Ready | First open | Repeat | Repeat p95 | List | New file | New file p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| x86-64 | 1,000 | 16.286 | 2.398 | 0.226 | 0.260 | 1.050 | 0.997 | 1.228 |
| x86-64 | 100,000 | 800.249 | 2.852 | 0.227 | 0.258 | 27.887 | 0.992 | 1.153 |
| ARM64 | 1,000 | 9.745 | 1.307 | 0.108 | 0.118 | 0.538 | 0.546 | 0.595 |
| ARM64 | 100,000 | 538.326 | 1.436 | 0.111 | 0.120 | 17.372 | 0.539 | 0.605 |

Mounting and listing decoded no extra files. The first open created one
checked copy. After 128 more files the cache held exactly the most recent
64. Eight workers then checked every byte of 258 overlapping reads per
mount while entries were evicted. The cache ended with 64 different
files totaling 8,704 bytes. The archive digest was identical before
mounting and after unmounting in all 20 trials.

The table below gives the median resident set of the `afc` process
from `/proc` at three points and the highest observed high-water mark
across the five trials. Units are MiB. These measurements exclude the
Python reader and the kernel's page cache.

| Host | Files | Ready | After listing | After concurrent reads | Peak |
| --- | ---: | ---: | ---: | ---: | ---: |
| x86-64 | 1,000 | 16.5 | 17.6 | 18.0 | 18.0 |
| x86-64 | 100,000 | 172.6 | 174.0 | 174.3 | 174.4 |
| ARM64 | 1,000 | 15.4 | 16.3 | 16.7 | 16.7 |
| ARM64 | 100,000 | 171.8 | 172.6 | 173.0 | 173.0 |

The time to open another small member stayed close to one millisecond
or less at both sizes. Most of the memory cost was already present when
the mount became ready.

### Keeping only the data the folder needs

The folder now releases the editable listing after building its directory
index. It keeps entry IDs in order, sizes and read capabilities, and stores
the names needed for decoded copies together. ZIP also releases the second
copy of each central record after validating the sizes, offsets and CRC-32.
The original central and local headers remain available for validation.
The SDK continues to share its snapshot.

A separate ARM64 Linux process measured each step with the same 100,000
short Deflate files and no kernel mount. Each row gives the median of
three fresh processes and the maximum high-water mark, in MiB. The
process opened the archive, built the Linux index, prepared the cache,
then decoded and checked the last entry. This isolates the cost of
retaining the listing from the cost of building it.

| Build | Listing | With index | Cache ready | Peak through cache setup |
| --- | ---: | ---: | ---: | ---: |
| [Before](https://github.com/stokaro/arcforge/commit/ade55437f404e5ca5cb643b761b9699bc762bace) | 136.6 | 166.0 | 166.0 | 166.0 |
| [Release the listing](https://github.com/stokaro/arcforge/commit/641e1368f26510a65339114d139f8649d8d9609a) | 136.6 | 166.0 | 124.8 | 168.2 |
| [Release duplicate ZIP metadata too](https://github.com/stokaro/arcforge/commit/48054550efcfcde717d655592318a448b4aacd96) | 119.9 | 149.4 | 108.2 | 151.6 |

The [installed package run](https://github.com/stokaro/arcforge/actions/runs/50670715957)
used [`066518f69`](https://github.com/stokaro/arcforge/commit/066518f691522eabcc36661a65a5b1660c2c2eae),
which adds the test workflow to `48054550e`. On each Ubuntu 24.04 host
the executable from the DEB matched the portable executable byte for byte.
The command above ran against `/usr/bin/afc`. Both archives matched the
earlier inputs by SHA-256. All 20 mounts passed the same checks for
open files, eviction, overlapping reads and unchanged source bytes.
The [x86-64](compact-x86_64.json) and [ARM64](compact-aarch64.json)
records include the executable digest, kernel and individual trials.

| Host | Files | Ready | After listing | After concurrent reads | Peak |
| --- | ---: | ---: | ---: | ---: | ---: |
| x86-64 | 1,000 | 17.0 | 17.8 | 18.1 | 18.2 |
| x86-64 | 100,000 | 114.4 | 115.1 | 115.5 | 156.9 |
| ARM64 | 1,000 | 14.9 | 15.6 | 16.0 | 16.0 |
| ARM64 | 100,000 | 112.4 | 113.1 | 113.5 | 154.8 |

At 100,000 entries resident memory at readiness fell 33.8% on x86-64
and 34.6% on ARM64. Peak memory fell 10.0% and 10.5% respectively.
The full listing still overlaps the directory index during setup.
At 1,000 entries the change at readiness was +0.5 MiB on x86-64 and
−0.5 MiB on ARM64.

The same latency measures in milliseconds were as follows.

| Host | Files | Ready | First open | Repeat | Repeat p95 | List | New file | New file p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| x86-64 | 1,000 | 14.106 | 1.915 | 0.196 | 0.228 | 0.802 | 0.948 | 1.144 |
| x86-64 | 100,000 | 624.347 | 2.413 | 0.188 | 0.221 | 27.021 | 0.928 | 1.202 |
| ARM64 | 1,000 | 15.007 | 1.887 | 0.148 | 0.169 | 0.784 | 0.810 | 1.031 |
| ARM64 | 100,000 | 713.297 | 1.921 | 0.149 | 0.193 | 21.108 | 0.869 | 1.110 |

Readiness at 100,000 entries took less time on x86-64 and more time on
ARM64. The two runs used different hosted machines, so they do not
establish a latency improvement. These trials cover short files. Large
solid blocks, throughput and thumbnail generation need separate tests.

## Recommendation

Give ArcForge its own read-only FUSE file system, written in Rust with the
`fuser` crate over `arcforge-core`, and open the mounted folder in the user's
file manager through `org.freedesktop.FileManager1`. It is the only option that
works in Files, Dolphin, Thunar, Nemo, Caja, the file chooser portals, the
terminal and every other program with one implementation, and it reads every
format ArcForge reads with ArcForge's own rules for names, links and
passwords. It needs no C library: `fuser` mounts through the setuid
`fusermount3` helper of the fuse3 package, which every tested distribution
already installs.

Do not build on GVfs. Its archive backend was deprecated and turned off by
default in GVfs 1.61.1 (June 2026), Ubuntu 26.10, Debian forky and Fedora 45
no longer ship it, and GVfs has no public API for a backend of another
project. A KIO worker would reach only KDE programs, has to be a C++ Qt plugin
that links the LGPL KIO library, and Dolphin opens archives as folders only
with a setting that is off by default. It can come later as an addition for
Dolphin, not as the base.

Keep the mount read-only at first. Edits belong in ArcForge's window, where
staged saving, checks and Undo already exist. Flatpak and Snap builds cannot
mount without a host helper, so the feature is unavailable there. A host
service for Flatpak was
[tried and decided against](../../docs/decisions/flatpak-host-service.md).

The [prototype](#prototype) mounts a ZIP with 100,000 entries in about 1.1 s,
lists a folder of 100 entries in 8 ms and a folder of 100,000 entries in
3.2 s with `ls -l` (0.9 s again from the kernel cache), and reads one member
at the end of a 200 MiB TAR.GZ in 0.3 s without keeping the rest. Its weak
points come from the core, not from FUSE: memory (164 MiB for 100,000
entries), about 0.5 s for every compressed member opened in a 100,000-entry
ZIP, a full decode before the first byte of a member, and no RAR yet. The
[follow-up tasks](#follow-up-tasks) address them.

## Options

| | GVfs archive backend | KIO archive worker | ArcForge KIO worker | FUSE: fuse-archive, archivemount, ratarmount | ArcForge FUSE (`fuser`) |
| --- | --- | --- | --- | --- | --- |
| Programs that see it | GIO programs (Files, Thunar, Nemo, Caja); others through gvfsd-fuse | KDE programs; others through kio-fuse | same as KIO | all | all |
| Status | deprecated, off by default since GVfs 1.61.1 | kio-extras 26.12, read-only | to be written | maintained (fuse-archive moved to a new repository) | prototype |
| Formats | libarchive | ZIP (stored, Deflate), TAR, 7z, ar; no RAR | ArcForge's | libarchive; ratarmount also its own TAR and ZIP readers | ArcForge's |
| Language and license | C, LGPL; private API | C++, LGPL KIO | C++ plugin plus a Rust helper | C++ Apache-2.0; C LGPL; Python MIT | Rust, MIT |
| Opens on double-click | no (downstream "Archive Mounter" desktop file only) | only with Dolphin's "Browse compressed files as folders" | same | no | through a desktop entry or menu command |
| Writes | no | no | possible later | archivemount rewrites the archive at unmount; ratarmount has an overlay | read-only first |

### GVfs and GNOME Files

`gvfsd-archive` builds its whole tree at mount with libarchive, restarts
libarchive from the start of the archive for every file it opens, cannot seek,
keeps no decoded data and runs one job at a time
([gvfsbackendarchive.c](https://gitlab.gnome.org/GNOME/gvfs/-/blob/1.62.0/daemon/gvfsbackendarchive.c),
[meson.build](https://gitlab.gnome.org/GNOME/gvfs/-/blob/1.62.0/daemon/meson.build)).
The slow random access is [issue 104](https://gitlab.gnome.org/GNOME/gvfs/-/issues/104),
open since 2009. In June 2026 the backend became a deprecated build option
that is off by default. The commit says that "Nautilus planned to integrate
archive browsing directly but this never materialized"
([852e34c8](https://gitlab.gnome.org/GNOME/gvfs/-/commit/852e34c8940bef1ea8425d6bc89def0a2b4e941b),
[meson_options.txt](https://gitlab.gnome.org/GNOME/gvfs/-/blob/1.62.0/meson_options.txt)).
Ubuntu 26.04 still ships it in gvfs-backends; Ubuntu 26.10
([file list](https://packages.ubuntu.com/stonking/amd64/gvfs-backends/filelist)),
Debian forky ([changelog](https://salsa.debian.org/gnome-team/gvfs/-/raw/debian/latest/debian/changelog))
and Fedora 45 ([spec](https://src.fedoraproject.org/rpms/gvfs/raw/rawhide/f/gvfs.spec))
do not. Upstream never had an "Open With Archive Mounter" entry; it was a
downstream desktop file, and the request to add one upstream was closed WONTFIX
([bug 567235](https://bugzilla.gnome.org/show_bug.cgi?id=567235)).

A backend of another project is not supported. gvfsd reads `.mount` files from
one system folder, `libgvfsdaemon` is private with no installed headers, and the
backend protocol is GVfs's own D-Bus interface
([mount.c](https://gitlab.gnome.org/GNOME/gvfs/-/blob/1.62.0/daemon/mount.c),
[commit 6c7585bd](https://gitlab.gnome.org/GNOME/gvfs/-/commit/6c7585bdc880d3b40ed07c236961bfb51b45adff):
"GVfs is a GIO module and should be used over GIO API only"). A backend
would have to be built against the source of each GVfs version.

Files does not need GVfs to show a FUSE mount. The GVfs udisks2 volume monitor,
which GNOME uses instead of GLib's, shows a mount under the user's home folder
(not under a folder whose name starts with a dot), under `/media` and under
`/run/media/$USER`, and filters no FUSE type except autofs
([should_include](https://gitlab.gnome.org/GNOME/gvfs/-/blob/1.62.0/monitor/udisks2/gvfsudisks2volumemonitor.c)).
It unmounts with `umount`, which util-linux allows for a user's own FUSE
mount ([gvfsudisks2mount.c](https://gitlab.gnome.org/GNOME/gvfs/-/blob/1.62.0/monitor/udisks2/gvfsudisks2mount.c),
[umount(8)](https://man7.org/linux/man-pages/man8/umount.8.html)). A mount
under `$XDG_RUNTIME_DIR` is not shown in the sidebar.

### KIO and Dolphin

kio-extras 26.12 has one archive worker with the protocols `tar`, `zip`,
`sevenz` and `ar` on KArchive. It implements listing, stat and get, nothing
else ([archive.json](https://invent.kde.org/network/kio-extras/-/blob/v26.12.0/archive/archive.json),
[kio_archivebase.cpp](https://invent.kde.org/network/kio-extras/-/blob/v26.12.0/archive/kio_archivebase.cpp)).
KZip reads only stored and Deflate members and has no decryption
([kzip.cpp](https://invent.kde.org/frameworks/karchive/-/blob/v6.33.0/src/kzip.cpp)).
For a compressed TAR, KTar first decompresses the whole archive into
`ktar-XXXXXX.tar` in the temporary folder
([ktar.cpp](https://invent.kde.org/frameworks/karchive/-/blob/v6.33.0/src/ktar.cpp)).
K7Zip decodes the packed streams into one block of memory. KArchive has no RAR
reader ([bug 421158](https://bugs.kde.org/show_bug.cgi?id=421158)).

Dolphin goes into an archive on double-click only when "Browse compressed
files as folders" (`BrowseThroughArchives`, default off) is on, and only when a
worker lists the file's exact MIME type as its `archiveMimetype`
([dolphinview.cpp](https://invent.kde.org/system/dolphin/-/blob/v26.12.0/src/views/dolphinview.cpp),
[dolphin_generalsettings.kcfg](https://invent.kde.org/system/dolphin/-/blob/v26.12.0/src/settings/dolphin_generalsettings.kcfg),
[kprotocolmanager.cpp](https://invent.kde.org/frameworks/kio/-/blob/v6.33.0/src/core/kprotocolmanager.cpp)).
A third-party worker can claim RAR and 7z; Krusader's `krarc` does
([krarc.json](https://invent.kde.org/utilities/krusader/-/blob/2fc9e88c26ca4275f16defdfe20656b75d019216/plugins/krarc/krarc.json)).
When two workers claim the same type, the winner depends on hash order, so
claiming ZIP or TAR next to kio-extras is unreliable. A worker must be a Qt
plugin with a `kdemain` entry, found under `kf6/kio`; KIO starts it in
`kioworker` and has no way to run a separate program
([worker.cpp](https://invent.kde.org/frameworks/kio/-/blob/v6.33.0/src/core/worker.cpp)).
There are no Rust bindings for KIO in
[cxx-kde-frameworks](https://invent.kde.org/libraries/cxx-kde-frameworks/-/tree/master/cxx-kde-frameworks/src).

A [comparison in Dolphin 26.08.1](../../docs/decisions/dolphin-archive-worker.md)
with this setting on and off led to the decision not to write a worker for now.

Dolphin shows any local folder, so a FUSE mount works there without a worker.
Solid lists only some FUSE types (sshfs, rclone, encfs and a few more), so a
`fuse.arcforge` mount does not appear in the Places panel
([fstabhandling.cpp](https://invent.kde.org/frameworks/solid/-/blob/v6.33.0/src/solid/devices/backends/fstab/fstabhandling.cpp)).

### FUSE file systems

- **fuse-archive** (Apache-2.0, C++ on libarchive). Google archived the
  repository in September 2026; its author continues it as
  [mount-archive](https://github.com/fdegros/mount-archive) (1.27 tested). By
  default it decodes the whole archive into an anonymous temporary file at
  mount; `lazycache` decodes on demand and keeps what it decoded. It asks for a
  ZIP password on the terminal and refuses encrypted 7z and RAR
  ([README](https://github.com/google/fuse-archive/blob/7704ecaffdb6/README.md)).
  It shows every link as stored, including links that leave the mount (see
  [Names and safety](#names-and-safety)).
- **archivemount** (LGPL). The original repository is unmaintained since
  2020; Debian and Ubuntu ship the
  [archivemount-ng](https://git.sr.ht/~nabijaczleweli/archivemount-ng) fork.
  Writes rebuild the whole archive at unmount; if that fails, "the changes are
  lost".
- **ratarmount** (MIT, Python). Builds an SQLite index next to the archive or
  in `~/.cache/ratarmount` and seeks in gzip, bzip2, xz and zstd streams
  through saved decoder positions. RAR needs the non-free `unrar` program
  ([README](https://github.com/mxmlnkn/ratarmount/blob/v1.3.0/README.md)).
- **mount-zip** (GPL-3.0, ZIP only). Archived by Google, continued as
  zipmount. Not tested.

None of them reads every format ArcForge reads, follows its name and link
rules, or can ask for a password through ArcForge's window. Running one of
them as a helper would also add a second set of parsing bugs.

### ArcForge's own FUSE file system

[`fuser`](https://github.com/cberner/fuser/tree/v0.21.0) 0.21.0 (MIT, MSRV
1.85) mounts without libfuse: it calls `mount(2)` when privileged and
otherwise the `fusermount3` helper
([fuse_pure.rs](https://github.com/cberner/fuser/blob/v0.21.0/src/mnt/fuse_pure.rs)).
It has unsafe code inside, as other dependencies do; ArcForge's crates stay
free of it. Its README says that the project no longer accepts pull requests
and that releases after 0.18 are written mainly by a coding agent with human
review. Pin it exactly and review each update. The async
[`fuse3`](https://github.com/Sherlock-Holo/fuse3) crate (MIT) is the fallback.

## Questions from the issue

### Desktops and the least code

| Desktop | GVfs backend | KIO worker | FUSE mount |
| --- | --- | --- | --- |
| GNOME Files, GTK file chooser | yes, while distributions ship it | no | yes |
| KDE Dolphin, KDE file dialog | no | yes | yes |
| Thunar, Nemo, Caja, PCManFM | through GIO | no | yes |
| Terminal, other programs | gvfsd-fuse path | kio-fuse path | yes |

One FUSE file system covers all of them. The probe is about 900 lines on top of
the core. A GVfs backend and a KIO worker would each be a separate C or C++
program for one desktop.

### Packages

- **DEB and RPM**: ship the mount helper (an `afc mount` command or a small
  `arcforge-mount` program) and depend on `fuse3`. Ubuntu 24.04 and 26.04
  desktops install fuse3 by default
  ([24.04 manifest](https://releases.ubuntu.com/24.04/ubuntu-24.04.5.1-desktop-amd64.manifest),
  [26.04 manifest](https://releases.ubuntu.com/26.04/ubuntu-26.04.1-desktop-amd64.manifest));
  on Debian 13 and Fedora 44 it comes with xdg-desktop-portal and flatpak.
- **AppImage**: the type 2 runtime itself mounts through a setuid
  `fusermount` from the host and stops its squashfuse process when the app's
  keep-alive pipe closes
  ([runtime.c](https://github.com/AppImage/type2-runtime/blob/fedfad51acc2/src/runtime/runtime.c)).
  A mount daemon that outlives the window must keep the AppImage mounted or run
  from a copy outside it.
- **Tarball**: the same as DEB, with fuse3 as a documented prerequisite.
- **Flatpak**: the sandbox's seccomp filter refuses `mount` and bubblewrap
  turns off setuid programs
  ([flatpak-run.c](https://github.com/flatpak/flatpak/blob/1.18.6/common/flatpak-run.c)).
  Pika Backup, Vorta and Cryptomator mount anyway with `--device=all`, a
  `fusermount3` wrapper that calls `flatpak-spawn --host`, and
  `--talk-name=org.freedesktop.Flatpak`, which runs commands outside the sandbox
  and draws a Flathub linter warning
  ([Pika Backup wrapper](https://github.com/flathub/org.gnome.World.PikaBackup/blob/812e31333cb4/fusermount-wrapper.sh),
  [Flathub linter](https://docs.flathub.org/docs/for-app-authors/linter)).
  There is no portal for mounts
  ([xdg-desktop-portal #102](https://github.com/flatpak/xdg-desktop-portal/issues/102),
  [#695](https://github.com/flatpak/xdg-desktop-portal/issues/695)).
- **Snap**: `fuse-support` is not auto-connected, mounts only under
  `~/snap/<name>/` and `/var/snap/<name>/`, and its policy says
  "Unprivileged fuse mounts are not supported at this time"
  ([fuse_support.go](https://github.com/canonical/snapd/blob/2.78/interfaces/builtin/fuse_support.go)).

### Opening and closing

- **Double-click**: the file manager runs the archive's default application.
  Ship a second desktop entry, "ArcForge (as Folder)", with the archive MIME
  types and an `Exec` line that mounts and opens the folder. It appears under
  Open With, and the user can make it the default. GNOME Files also extracts an
  archive itself when Files is the default for its type
  ([nautilus-mime-actions.c](https://gitlab.gnome.org/GNOME/nautilus/-/blob/51.2/src/nautilus-mime-actions.c)).
- **Open as Folder in a context menu**: a Dolphin service menu in
  `share/kio/servicemenus/`, executable unless the package installs it as
  root ([kfileitemactions.cpp](https://invent.kde.org/frameworks/kio/-/blob/v6.33.0/src/widgets/kfileitemactions.cpp)).
  GNOME Files has no menu entry for other programs except extensions, which
  load only from a system folder, or user scripts; Open With is the supported
  way.
- **From ArcForge**: a menu command mounts the open archive and calls
  `ShowFolders` on [`org.freedesktop.FileManager1`](https://www.freedesktop.org/wiki/Specifications/file-manager-interface/),
  which Files and Dolphin implement; `crates/platform-linux` already uses this
  interface.
- **File chooser portal**: since xdg-desktop-portal-gnome 47 the GNOME file
  chooser is Files itself, and a picked file must be a local path
  ([NEWS](https://gitlab.gnome.org/GNOME/xdg-desktop-portal-gnome/-/blob/51.0/NEWS),
  [nautilus-portal.c](https://gitlab.gnome.org/GNOME/nautilus/-/blob/51.2/src/nautilus-portal.c)).
  A file inside a FUSE mount is a local path, so the document portal can pass
  it to a sandboxed app. KDE's portal mounts non-local KIO URLs through
  kio-fuse for the same reason
  ([filechooser.cpp](https://invent.kde.org/plasma/xdg-desktop-portal-kde/-/blob/v6.8.4/src/filechooser.cpp)).
  Not tested end to end.
- **Where to mount**: under `$XDG_RUNTIME_DIR/arcforge/`, one folder per
  archive. It is outside the home folder, so Baloo does not crawl it, and
  systemd removes the folder at the last logout. The cost is that no sidebar
  lists it. A mount under the home folder gets a sidebar entry with Unmount
  in Files, but Baloo then reads the whole archive (see
  [Indexers](#indexers-and-thumbnailers)). The GVfs monitor honors an
  `x-gvfs-show` mount option, which might bring the sidebar entry back for a
  runtime-folder mount; that was not tested.
- **Closing**: `fusermount3 -u`, an ArcForge command, an idle timeout when
  nothing is open in the mount, and the sidebar's Unmount where Files shows
  the mount. If the daemon dies, the kernel answers ENOTCONN until the mount is
  removed; `auto_unmount` (fusermount3 3.15 or later) removes it
  ([mount.fuse3.8](https://github.com/libfuse/libfuse/blob/fuse-3.18.3/doc/mount.fuse3.8)).
  kio-fuse is a model for the session side: a user unit that is part of the
  graphical session and unmounts lazily when it stops
  ([kio-fuse.service.in](https://invent.kde.org/system/kio-fuse/-/blob/1950ef632c02/data/kio-fuse.service.in)).

### When the archive changes or moves

The original probe treated a rename as a changed file. The Linux
[helper](../../apps/arcforge-cli/src/mount/volume/relocation.rs) keeps
a descriptor to the original file and asks the kernel where that file
moved. [inotify](https://man7.org/linux/man-pages/man7/inotify.7.html)
reports a move of the watched inode. Events can coalesce. A move event
alone cannot establish that the data stayed the same. In particular,
inotify does not report every change through a memory mapping.

The [mount contract](../../docs/architecture.md#read-only-archive-folders-on-linux)
also checks the identity and metadata of the held file, the names on
disk and the new index. The helper accepts neither a matching name nor
an identical directory as proof of identity. There is no search through
nearby folders. A move costs another open and index comparison. Regular
reads do not scan the archive for a move. The helper discards cached
copies and keeps the existing mount path, open handles and directory
positions only after a match. It unmounts on a real or ambiguous change.

The [FUSE replay](../../scripts/verify_linux_archive_mount.py) checks
both original and fresh handles, the mounted folder label, a busy
unmount, an edit with the old timestamp, removal and reuse of the initial
name. The large case times a move and two reads in a 100,000-entry ZIP.
The probe compares the original archive bytes again after unmounting.

On [Ubuntu 24.04 with FUSE](https://github.com/stokaro/arcforge/actions/runs/50832390460),
the 100,000-entry ZIP was ready in 1.810 s on x86-64 and 2.409 s on
ARM64. Moving the archive, reading an open handle and opening it again
by name took 1.855 s and 2.420 s respectively. These are single runs of
the same replay on each architecture. A move still pays roughly the cost
of indexing the whole archive.

A FUSE file system gets no inotify events for its own changes, so a file
manager does not see a refreshed folder until the user reloads it
([dir.c](https://github.com/torvalds/linux/blob/v7.3/fs/fuse/dir.c)).

For comparison: gvfsd-archive has no check and serves a stale tree; the KIO
worker reopens the archive when its time changes; fuse-archive with its default
cache keeps serving the decoded copy.

### Speed

Medians of three runs in milliseconds, with the archives in the page cache
(gvfsd-archive's one-folder archives: one run each). "Mount" ends when the
mount point answers; "root" adds `ls -l` of the top folder, and "folder" is
`ls -l` of one folder. For gvfsd-archive the listings are
`gio list -a standard::size` through GIO, not through its FUSE path. KIO has
no mount: each `kioclient` call starts a
worker that opens the archive again, while Dolphin keeps one worker with the
archive open until it is idle for 3 minutes. The `afc` rows are ArcForge's
command line (`afc list` of the whole archive, `afc extract --include` of one
member) for comparison. [bench.py](bench.py) ran everything and
[results.jsonl](results.jsonl) has every run.

**100,000 entries in 1,000 folders of 100.** ZIP 12.5 MB, TAR 206 MB,
TAR.GZ 2.5 MB.

| Reader | ZIP: mount + root | TAR | TAR.GZ | One folder of 100 | Peak memory, ZIP |
| --- | ---: | ---: | ---: | ---: | ---: |
| ArcForge probe | 1,121 | 1,201 | 770 | 8 | 164 MiB |
| fuse-archive | 1,362 | 549 | 506 | 12 | 60 MiB |
| fuse-archive, lazycache | 1,091 | 336 | 369 | 11 | 60 MiB |
| archivemount | 1,041 | 306 | 312 | 5 | 171 MiB |
| ratarmount, first run writes the index | 1,861 | 5,500 | 5,979 | 26 | 200 MiB |
| ratarmount, index exists | 1,273 | 897 | 999 | 26 | 200 MiB |
| gvfsd-archive | 1,674 | 1,234 | 1,081 | 13 | 218 MiB |
| KIO worker, per call | 5,663 | 750 | 809 | 6,026 | not measured |
| `afc list` | 1,066 | 1,170 | 749 | | |

**One folder with 100,000 entries.** `ls -l` of the folder; the second
time comes from the kernel's cache where the reader allows it.

| Reader | ZIP: mount | `ls -l` | again | TAR: mount | `ls -l` | again |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| ArcForge probe | 1,060 | 3,210 | 862 | 1,127 | 3,352 | 849 |
| fuse-archive | 1,229 | 14,120 | 11,965 | 479 | 16,213 | 12,040 |
| fuse-archive, lazycache | 1,035 | 13,891 | 11,460 | 277 | 13,727 | 11,553 |
| archivemount | 1,047 | 8,296 | 7,900 | 318 | 8,172 | 7,945 |
| ratarmount, index exists | 1,084 | 32,781 | 31,350 | 689 | 33,004 | 31,849 |
| gvfsd-archive | 295,685 | 3,553 | 3,904 | 285,220 | 3,686 | 3,489 |
| KIO worker, per call | 5,537 | 6,746 | | 788 | 1,274 | |

gvfsd-archive keeps the children of a folder in a singly linked list and
searches it for every new entry
([gvfsbackendarchive.c](https://gitlab.gnome.org/GNOME/gvfs/-/blob/1.62.0/daemon/gvfsbackendarchive.c#L293-325)),
so one folder of 100,000 entries took almost five minutes to mount. Among the
FUSE readers the probe answers `ls -l` fastest: it uses the low-level FUSE
interface, serves the folder from memory, and lets the kernel cache names and
attributes for an hour. The others go through libfuse's path-based interface.
The probe does not implement READDIRPLUS yet, which would save one request
per entry.

**One 64 KiB member at the end of a 200 MiB payload.** 100 files of 2 MiB of
text, then `zz/last.txt`: TAR.GZ 30.9 MB, solid 7z (LZMA2) 26.0 MB, solid RAR5
31.1 MB, ZIP (Deflate) 31.6 MB. "Copy" is the decoded data the reader keeps on
disk while the mount stays.

| Reader | TAR.GZ: mount + read | again | 7z: mount + read | again | RAR: mount + read | again | ZIP | Copy |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| ArcForge probe | 597 | 0 | 915 | 0 | refused (ENOTSUP) | | 10 | the member |
| fuse-archive | 354 | 0 | 787 | 0 | 792 | 0 | 383 | 200 MiB |
| fuse-archive, lazycache | 579 | 0 | 645 | 0 | 1,433 | 0 | 9 | what was read |
| archivemount | 627 | 293 | could not stat members | | 1,418 | 723 | 9 | none |
| ratarmount | 1,534; 809 with index | 0 | 2,019 | 639 | failed, needs `unrar` | | 733 | index |
| gvfsd-archive | 683 | 336 | mount failed | | 1,482 | 725 | 47 | none |
| KIO worker, per call | 506 | | wrong bytes | | no RAR reader | | 72 | KTar: whole TAR |
| `afc extract` | 598 | | 900 | | 264 | | 8 | |

- The probe decodes only up to the requested member and keeps only that
  member: 0.1 MiB on disk for the TAR.GZ, against 200 MiB for fuse-archive's
  default cache. A second read comes from the kernel's page cache.
- The probe's 7z read (0.9 s) is 40% slower than libarchive's (0.64 s); the
  [follow-up](solid/README.md) isolated that gap in the raw LZMA2 reader
  on x86-64. Inlining length decoding reduced the cost on ARM64.
- Every open of a compressed member of the 100,000-entry ZIP took about
  0.5 s, whichever member it was, against 4 ms in the 103-entry ZIP. The core
  starts a stream over the whole archive for each private copy
  (`begin_stream` in `preview_spool.rs`). File managers and indexers open
  many small files, so this matters more than the decode itself.
- The probe refuses RAR members because the core's private copy does not
  take the RAR provider yet; `afc extract` reads the same member in 0.26 s.
- gvfsd-archive could not mount a 7z larger than its read buffer ("Current
  client reader does not support seeking a device"); a 7z of a few bytes
  mounted. archivemount listed the 7z but could not stat its members.
- KIO returned another member's bytes for the 7z written by `afc`, and
  returned the right bytes for a 7z of the same files written by 7-Zip 26.00.
  7-Zip tests the `afc` archive as correct, and libarchive and ArcForge read it.
  The difference between the two writers was not found.

Canceling works through the kernel: when the reading program is interrupted,
the kernel sends a FUSE interrupt and the probe cancels the decode. A `cat`
stopped after 0.3 s left the log line "archive operation canceled", and the
next read decoded the member again. There is no progress display: a file
manager that copies a large compressed member shows nothing until the probe
has decoded it. Task 3 below fixes the wait; ArcForge could also show the
helper's work in its own window.

### Decoded data, memory and disk

The probe decodes a member only when a program opens it, into a private file
in the core's session folder (`/tmp/arcforge-UID/session-*/work-N/`). Handles
on the same member share it. The 8 most recently closed copies stay for a
program that opens the file again, as a thumbnailer and then a viewer do; the
rest are removed at once, and all at unmount. After a crash the core's next
session removes abandoned folders. A product needs a disk budget that keeps
ArcForge's free-space reserve, and a cache of whole solid blocks, so that
copying many files out of a solid 7z or RAR does not decode the block again for
each file.

fuse-archive's default takes the opposite trade: the mount decodes the whole
archive into an anonymous temporary file (200 MiB for the 30 MB test archive)
and every read after that is instant. KTar does the same for a compressed TAR.
ratarmount keeps an index of 0.5 to 10 MB per archive next to the archive or
in `~/.cache/ratarmount`, which outlives the mount.

The probe's memory is the core's listing: 164 MiB for 100,000 entries, against
45 to 60 MiB for fuse-archive. The snapshot keeps hex strings of raw headers for
each entry. A mount needs only names, sizes, times and the data a read needs.

### Indexers and thumbnailers

[gui.sh](gui.sh) mounted two archives with the probe in separate Files,
Dolphin, LocalSearch and Baloo sessions and logged which program listed
folders and opened files in the mount
([gui-observations.txt](gui-observations.txt),
[screenshots](../../screenshots/linux-archive-folder/README.md)).

- **GNOME Files** treats the mount as local. GLib calls a mount remote only
  for NFS, SMB and `fuse.sshfs`
  ([glocalfile.c](https://gitlab.gnome.org/GNOME/glib/-/blob/2.90.3/gio/glocalfile.c#L2904-2924)),
  and Files counts the items of folders, thumbnails files up to 50 MB and
  searches recursively only on local files
  ([gschema](https://gitlab.gnome.org/GNOME/nautilus/-/blob/51.2/data/org.gnome.nautilus.gschema.xml#L85-141)).
  Showing the root of the 100,000-entry ZIP made Files list all 1,000
  subfolders to print "100 items" next to each; showing a folder of two
  images made it open both, which decoded the compressed one. The
  prototype container could not launch bubblewrap. The [later trial](#thumbnails-in-a-solid-block)
  exercised the thumbnailer on an Ubuntu runner.
- **Dolphin** treats every `fuse.*` mount whose source is not a `/dev` path as
  remote storage
  ([kmountpoint.cpp](https://invent.kde.org/frameworks/kio/-/blob/v6.33.0/src/core/kmountpoint.cpp#L943-952)),
  and by default makes no previews of remote files
  ([previewssettingspage.cpp](https://invent.kde.org/system/dolphin/-/blob/v26.12.0/src/settings/interface/previewssettingspage.cpp#L156-169)).
  It listed only the folder on screen and opened no file.
- **LocalSearch** indexes the whole home folder since 3.11 but does not
  descend into mount points
  ([tracker-file-notifier.c](https://gitlab.gnome.org/GNOME/localsearch/-/blob/3.12.0/src/indexer/tracker-file-notifier.c#L516-524)).
  With the mount at `~/Documents/tree.zip` it indexed the rest of the home
  folder and sent no request to the mount.
- **Baloo** leaves out only mounts that Solid reports as removable, optical,
  network or fstab devices and does not check the file system type
  ([storagedevices.cpp](https://invent.kde.org/frameworks/baloo/-/blob/v6.33.0/src/file/storagedevices.cpp#L137-172)).
  With the same mount, it listed all 1,001 folders, recorded 101,007 files in
  two minutes, queued 99,854 of them for content extraction, and its
  extractor had opened 297 files, each costing a decode of about 0.5 s.
  Left running, it would decode the whole archive one member at a time.

ArcForge mounts below `$XDG_RUNTIME_DIR`, outside the default locations
both indexers monitor. Explicitly opening a folder can still trigger
directory counts and thumbnail requests. In a solid archive, reaching
the last picture can mean decoding a long prefix.

### Indexing under the runtime directory

Neither LocalSearch 3.11.2 nor Baloo 6.24.0 listed a directory or
read a file on the mount in 90 seconds of observation per indexer.
Each indexed two ordinary files in **Documents**, one present at startup
and one added later. Searching for a third name present only inside
the mounted ZIP returned no match.

The [Ubuntu 26.04 x86-64 run](https://github.com/stokaro/arcforge/actions/runs/50782142310/job/156710936367)
used `32e8abdb6` with counters in the FUSE callbacks and FUSE 3.18.2.
Each [disposable session](https://github.com/stokaro/arcforge/blob/6cba1ee9b7b3b3b43575e2e5e1144b969a29f567/scripts/check_runtime_index.sh)
kept its home and runtime directories separate. The [observer](https://github.com/stokaro/arcforge/blob/6cba1ee9b7b3b3b43575e2e5e1144b969a29f567/scripts/check_runtime_index.py)
mounted a ZIP with 1,537 files before starting the indexer. Lookup,
directory open, both directory read operations, file open and file read
all stayed at zero. After stopping each indexer, reading the third file
by its path produced one lookup, one open and two reads. The file matched
the expected contents. Both helpers unmounted and left the ZIP unchanged.

This checks the default search locations on those profiles. A user can
still point a search tool directly at the folder.

### Thumbnails in a solid block

Opening **Pictures** in either manager produced all eight previews.
The helper decoded the 128 MiB prefix once instead of eight times.
The [full displays](../../screenshots/linux-archive-folder/README.md#thumbnails-in-a-mounted-solid-archive)
show the result. The savings are in helper work. They do not predict
how fast a particular file manager will show the images.

| File manager | Cold fills | Helper CPU time | Bytes read by the helper | First poll with all eight thumbnails |
| --- | ---: | ---: | ---: | ---: |
| Files 46.4, before | 8 | 0.33 s | 1,282,902 | 2.50 s |
| Files 46.4, after | 1 | 0.04 s | 301,747 | 2.00 s |
| Dolphin 23.08.5, before | 8 | 0.32 s | 1,283,144 | 1.25 s |
| Dolphin 23.08.5, after | 1 | 0.03 s | 302,671 | 1.55 s |

These are single observations on separate Ubuntu 24.04 x86-64 runners.
The [baseline](https://github.com/stokaro/arcforge/actions/runs/50753899963/job/156616863701)
used the sources at `3efbd42d8`. The [second run](https://github.com/stokaro/arcforge/actions/runs/50776187291/job/156690795437)
used `bab18b3e9`. Both ran the release CLI with temporary counters.
The CPU column uses process ticks from `/proc`, sampled over the same
roughly seven seconds as `rchar`. The byte count includes cached and
non-disk reads. The replay polled the thumbnail cache every 250 ms.
It did not time display refreshes. With the same images in a regular
folder, all eight cache keys appeared at 0.50 s in Files and 0.75 s
in Dolphin in both runs.

The [fixture and observer](https://github.com/stokaro/arcforge/blob/17b1f81e195734c30bf7b7308917cb8be26edf71/scripts/check_solid_thumbnails.py)
use one solid 7z block. Its first member repeats the bytes 0 through
255 to fill 128 MiB. The next eight members are unmodified application
artwork. Files launched bubblewrap 0.9.0 eight times. Dolphin had
remote previews explicitly enabled. After the change, each session
recorded one decoder pass for eight files, eight different thumbnail
keys, eight byte matches on reread and a clean unmount.

[Read-ahead](../../docs/architecture.md#read-only-archive-folders-on-linux)
applies to any reader. One pass can keep up to 16 files and 4 MiB of
payload, including the requested file. Small adjacent files ahead
and [earlier files across a gap](cache.md) must share the directory
and the compression stream. A later request outside that group can
still need another pass.

### Names and safety

| Case | Probe | fuse-archive 1.27 |
| --- | --- | --- |
| Name that is not UTF-8 (CP437 in a ZIP without the UTF-8 flag) | the core's decoding, `Müller.txt` | raw bytes, shown as invalid UTF-8 |
| `../outside.txt` | left out | `outside.txt` at the root |
| `/absolute.txt` | `absolute.txt` at the root | `absolute.txt` at the root |
| Two members with one name | `readme.txt (2)` | `readme (1).txt` |
| Names that differ only in case | both shown (Linux is case-sensitive) | both shown |
| Link to `../Docs/readme.txt` | shown | shown |
| Link to `/etc/hostname`, `../..` or `self/../..` with `self -> .` | left out | shown; reading follows them to files outside the archive |
| Hard link in a TAR | a file with the target's data | a hard link |
| FIFO in a TAR | left out | shown unless `nospecials` |
| Encrypted member | listed, `EACCES` on open | mount refused without the password (exit 20) |
| Nested archive | a file; mounting it from inside the mount works | a file |

A link that leaves the mount lets any program that reads the folder reach a
file outside the archive. The probe resolves each link the way the kernel
would, through the other links of the tree, and leaves it out when it climbs
above the root. Case collisions matter only when a user copies the folder to a
case-insensitive volume; the copy, not the mount, has to deal with them.

Encrypted members need a password prompt from ArcForge, not from the daemon's
terminal. The daemon can ask the running app over D-Bus, or ArcForge can ask
before it mounts, as it does for opening. Until then the probe returns
`EACCES`.

### Writing

Read-only first. archivemount shows the risk of the alternative: it rebuilds
the archive when the mount ends, and a failure loses the edits. If writes come
later, they should go into ArcForge's staged editing, be saved only when the
user saves in ArcForge (stage, verify, atomic publish), and keep Undo. The
mount would show the staged state.

### Licenses

The probe links only MIT and Apache-licensed crates: `fuser` (MIT) and its
dependencies (`nix` MIT, `libc` MIT or Apache-2.0, `zerocopy`, `page_size`,
`ref-cast`). `fusermount3` is GPL-2.0 but runs as a separate setuid program and
is not linked
([LICENSE](https://github.com/libfuse/libfuse/blob/fuse-3.18.3/LICENSE)).
The GPL and LGPL candidates (mount-zip, archivemount, GVfs, KIO,
nautilus-python) were not used. A KIO worker, if written later, links LGPL KIO
and must stay a separate plugin, outside the MIT crates.

## Prototype

[`research/linux-archive-folder/mount`](https://github.com/stokaro/arcforge/tree/probe/linux-archive-folder/research/linux-archive-folder/mount)
on the probe branch; its README describes the behavior and limits.

```sh
git switch probe/linux-archive-folder
cargo build --locked --release -p arcforge-mount-probe
arcforge-mount-probe archive.zip folder    # stays in the foreground
fusermount3 -u folder
```

![A ZIP mounted by the probe in GNOME Files, with Unmount in the sidebar](../../screenshots/linux-archive-folder/01-files-names.png)

The [screenshots](../../screenshots/linux-archive-folder/README.md) show the
test ZIP in Files and Dolphin: a CP437 name decoded as `Müller.txt`, the
duplicate shown as `readme.txt (2)`, the path `../outside.txt` and three links
that leave the archive missing, `/absolute.txt` at the root, and the
100,000-entry ZIP. Under the home folder Files lists each mount in its sidebar
with an Unmount button; Dolphin does not list it under Places.

Other checks in the lab:

- `touch` and writes fail with "Read-only file system".
- Renaming or replacing the archive makes every later open fail with "Stale
  file handle", and the log says "archive source changed".
- An archive inside the mount can be mounted again from there.
- An encrypted ZIP member is listed with its size, and opening it fails with
  "Permission denied"; the other members read normally.
- After unmounting, the core's session folder with the decoded copies is gone.

## ArcForge on the desktop

[The product captures](../../screenshots/linux-archive-folder/README.md)
show **File › Open as Folder** and **File › Mounted Archives** with
the installed helper interface. The [Linux run on Ubuntu 24.04](https://github.com/stokaro/arcforge/actions/runs/50744701899/job/156587730269)
observed three mounts and four `ShowFolders` calls. Revisiting a
mount used its current path. A request from a file manager selected the
right document out of two windows. The command-line tool can list and
[unmount](../../docs/automation.md#find-and-close-an-archive-folder)
a folder after the desktop exits. Neither entry point deletes a folder
that another program is reading.

The mount appeared in the Files sidebar in a trial with the runtime
directory inside the home folder. With a separate runtime directory,
`gio mount -li` did not show it. In a [separate flag trial](https://github.com/stokaro/arcforge/actions/runs/50740062154/job/156572942238)
`fusermount3` on Ubuntu 24.04 rejected `x-gvfs-show`. ArcForge leaves
that option out. Its own list works independently of the sidebar.

The DEB and RPM expose the command for one local archive. Three file
managers use a second Open With handler. Dolphin uses a service action.
The [Linux adapter](../../crates/platform-linux/README.md#request-a-folder-from-the-file-manager)
records why there is only one ordinary ArcForge handler on Plasma.
The [launch tests](../../scripts/test_linux_desktop_entry.py) check
the defaults in new profiles and the effect of explicitly choosing
folder mode for ZIP.

## Follow-up tasks

The original list from [#1](https://github.com/stokaro/arcforge/issues/1)
is preserved below. Track desktop integration in
[#893](https://github.com/stokaro/arcforge/issues/893) and
[#894](https://github.com/stokaro/arcforge/issues/894), thumbnails in
[#895](https://github.com/stokaro/arcforge/issues/895), packages in
[#896](https://github.com/stokaro/arcforge/issues/896) and stress tests in
[#897](https://github.com/stokaro/arcforge/issues/897).
The optional host service for Flatpak was studied in
[#902](https://github.com/stokaro/arcforge/issues/902).

1. **Mount helper in the Linux platform crate.** A small program, or an `afc
   mount` command, that owns the FUSE sessions, mounts under
   `$XDG_RUNTIME_DIR/arcforge/`, and unmounts on request, when idle, and at
   logout.
2. **Compact listing for mounts.** Keep only names, sizes, times and entry ids
   for a mount, so that 100,000 entries cost tens of MiB instead of the
   core snapshot's 164 MiB, and answer READDIRPLUS.
3. **Answer reads while a member decodes.** Write decoded bytes into the
   private copy as they come and answer each read as soon as its range is
   there, so the first bytes of a large compressed member do not wait for
   the whole member.
4. **Solid block cache with a disk budget.** Keep decoded solid blocks of
   7z, RAR and compressed TAR in the session folder within a budget that
   keeps the free-space reserve, so that copying many files out of one block
   decodes it once.
5. **RAR members through the checked copy.** Let the core's private copy take
   RAR members, so that a mounted RAR reads like a mounted 7z.
6. **Open one member without a pass over the archive.** A private copy of one
   member of a 100,000-entry ZIP costs 0.5 s before any decoding; make the
   cost independent of the entry count.
7. **Follow a changed or moved archive.** The helper now
   [follows verified moves](#when-the-archive-changes-or-moves) and
   unmounts with a reason when the file changes.
8. **Passwords for mounts.** The [desktop and CLI](../../screenshots/protected-folders/README.md)
   now ask for explicit permission before mounting a decrypted view.
   A locked view returns `EACCES` on protected files.
9. **Open as Folder in ArcForge.** A command that mounts the open archive and
   shows it with `org.freedesktop.FileManager1.ShowFolders`, a list of
   mounted archives with Unmount in the app and the CLI, and a check whether
   `x-gvfs-show` puts a runtime-folder mount into the Files sidebar.
10. **Open as Folder from the file managers.** A second desktop entry,
    "ArcForge (as Folder)", for Open With and as a possible default, and a
    Dolphin service menu; check both on GNOME, KDE, Xfce and Cinnamon.
11. **Thumbnailers and indexers against a mount.** Measure Files thumbnails
    (real bubblewrap) and Dolphin with previews of remote files turned on
    against a large solid archive, and limit what a thumbnailer can make the
    helper decode. See the [measurements](#thumbnails-in-a-solid-block).
12. **Packages for the helper.** DEB and RPM depend on fuse3, the tarball
    names it as a prerequisite, the AppImage runs the helper so that it
    outlives the window, and Flatpak and Snap builds report the command as
    unavailable.
13. **Flatpak decision.** Keep the sandbox intact. Without a supported
    mount channel, disable **Open as Folder** with a reason. Keep browsing,
    editing and extraction available. A host service was
    [prototyped](flatpak.md#prototype-of-a-host-service) and
    [decided against](../../docs/decisions/flatpak-host-service.md).
14. **Nested archives in a mounted folder.** [Implemented](../../docs/automation.md#read-an-archive-as-a-folder-on-linux).
    Use the location bar to enter `Atlas.zip!`. The regular file stays
    available as `Atlas.zip`. [Files and Dolphin](../../screenshots/nested-archive-folders/README.md)
    show how to go back and copy the original.
15. **Stress and fuzz the mount.** Hostile names and links, folders with
    100,000 entries, parallel readers, killed readers, unmount while busy, and
    an archive replaced during a read.
16. **Keep fuser pinned and reviewed.** Pin the exact version, review each
    update by hand, and keep the `fuse3` crate as the fallback.
17. **7z from afc in KIO.** Find out why KArchive's 7z reader returns another
    member's bytes for a solid 7z written by `afc`, and fix the writer or
    report the reader bug.
18. **LZMA2 decoding speed.** The [paired measurements](solid/README.md)
    separate the raw stream, archive reader and file-manager costs. The
    x86-64 gap remains in the raw decoder.
19. **Optional KIO worker for Dolphin.** [Decided against for now](../../docs/decisions/dolphin-archive-worker.md),
    with the smallest useful design and four conditions for deciding again.

## Reproduce

The lab is a disposable Ubuntu 26.04.1 container (x86_64, 6 cores) on an
Ubuntu 24.04 host with Linux 7.0. [lab-setup.sh](lab-setup.sh) lists the
packages and builds fuse-archive; tested versions: Files 50.2.2, Dolphin
25.12.3, GVfs 1.60.0, kio-extras 25.12.3, LocalSearch 3.11.2, Baloo 6.24.0,
fuse3 3.18.2, libarchive 3.8.5, archivemount 1b, fuse-archive 1.27,
ratarmount 1.3.0. The archives come from [make_fixtures.py](make_fixtures.py);
`afc create --solid` wrote the 7z and RAR forms.

```sh
python3 -I make_fixtures.py fx
(cd fx/trees/payload && afc create ../../payload.7z data zz --solid \
    && afc create ../../payload.rar data zz --solid)
dbus-run-session -- python3 -I bench.py fx results.jsonl
python3 -I summarize.py results.jsonl
bash gui.sh fx gui-results
```

The container needs `--device /dev/fuse --cap-add SYS_ADMIN` and
`--security-opt apparmor=unconfined`. The host's AppArmor profile for
`/usr/bin/fusermount3` attached inside the container and stopped the helper
from loading libc, so `lab-setup.sh` moves it to another path. GNOME's
thumbnailers and glycin run in bubblewrap, which could not create a user
namespace in this container; thumbnails in Files were therefore not observed.
[results.jsonl](results.jsonl) holds every run.

The comparison of Dolphin's archive folders with **Open as Folder with
ArcForge** ran in an Ubuntu 26.10 container (ARM64) with Dolphin, kio-extras
and Ark 26.08.1, kio-fuse 5.1.1, FUSE 3.18.3, Mousepad, Openbox, Xvfb,
xdotool, xclip and ImageMagick. It needs the same container options.
[compare.sh](dolphin/compare.sh) makes the archives, runs Dolphin with the
setting off and on, and writes pictures and
[observations.jsonl](dolphin/observations.jsonl).
