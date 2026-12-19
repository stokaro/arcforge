# FSKit archive volume probe

A read-only FSKit module that shows a ZIP, TAR or gzip-compressed TAR as a
volume, and a small host application that mounts it. It answers the questions
of [the Finder mount research](../README.md) on the `p2/batch-5-finder` branch.
It is a probe, not ArcForge code: the readers here are written in Swift for
the measurement and duplicate the Rust readers in `crates/core`. Do not merge
this branch.

Run it only in a disposable macOS 26.4 or later virtual machine. It mounts
volumes, changes FSKit settings, and the measurement script drives Finder and
takes screenshots.

## What it does

- `Extension/` is the FSKit module (`FSUnaryFileSystem`, path URL resources).
  It reads the archive's directory at load time, builds an in-memory tree, and
  answers lookups, directory enumeration, attributes, reads and extended
  attributes. Every write, create, rename, delete and attribute change returns
  `EROFS`.
- ZIP: central directory with ZIP64, UTF-8 and Unicode path extra fields,
  CP437 names, extended timestamps and Unix modes. Stored members are read in
  place. Deflated members up to 1 MiB are inflated into memory on first read.
  Larger ones are inflated forward into an unlinked temporary file, as far as
  the reads have reached. Encrypted members are listed with mode 000 and fail
  with `EACCES`.
- TAR: ustar, GNU long names, pax names, sizes and times, hard links as copies.
  Members are read in place.
- TAR.GZ: one pass at load time records an access point (32 KiB window) every
  4 MiB of output. A read starts at the nearest access point or at a decoder
  that already sits before the offset, so a member near the end is not decoded
  from the start.
- Names: `..` components, NUL bytes and names over 255 bytes hide the entry.
  Absolute names lose the leading slash. Links that point outside the archive
  are hidden. The first of two entries with one name wins.
- Each item carries the archive's `com.apple.quarantine` value.
- The root has an extended attribute `org.arcforge.probe.stats` with JSON
  counters: lookups and misses by kind, enumerations, reads, refused writes,
  extended attribute calls, resident memory and cache size
  (`xattr -p org.arcforge.probe.stats MOUNTPOINT`). The hidden file
  `.arcforge-probe-stats` at the root holds the same JSON, but the kernel
  caches file data, so it shows only the first snapshot.

`App/` is the host application (`ArchiveMount`):

```sh
ArchiveMount mount ARCHIVE [MOUNTPOINT]   # runs mount -F -t arcforgefs -o rdonly,...
ArchiveMount mount-api ARCHIVE            # FSClient.mountSingleVolume, macOS 27 only
ArchiveMount unmount MOUNTPOINT
ArchiveMount extensions                   # FSClient.installedExtensions
```

Opened from Finder (Open With) it mounts the archive under the temporary
folder and opens the mount in a Finder window.

`Check/main.swift` builds `archive-check`, which uses the module's readers
without FSKit, to verify fixtures on any Mac. `Check/list_folder.swift` times a
folder listing with resource keys. `make_fixtures.py` writes the fixtures and
their manifests. `verify_mount.py` compares a mounted volume with a manifest.
`measure.py` runs the timed steps, and `finder_listing.py` times how long
Finder takes to show a big folder.

## Build

Xcode 26.4 or later, Apple silicon. There is no team, so everything is signed
ad hoc.

```sh
sh research/finder-archive-mount/fskit-probe/build.sh OUT
sh research/finder-archive-mount/fskit-probe/build.sh OUT-sandbox sandbox
python3 -I research/finder-archive-mount/fskit-probe/make_fixtures.py FIXTURES --big
OUT/archive-check FIXTURES/big.tar.gz FIXTURES/big.tar.gz.json
```

## Run in a disposable virtual machine

There is no team, so a stock macOS 26 refuses the module twice: the switch in
System Settings > General > Login Items & Extensions does not stay on for a
module without a team ID, and AMFI refuses to start an ad hoc binary that
carries the restricted entitlement `com.apple.developer.fskit.fsmodule`. The
probe ran in a Tart clone of the macOS 26.6.2 test image (SIP disabled) with
these changes, made only inside the clone:

```sh
sudo nvram boot-args="amfi_get_out_of_my_way=1"
sudo reboot
# after the restart, as the user who mounts:
cp -R "Archive Mount Probe.app" /Applications/
open -a "Archive Mount Probe"            # registers the module
P=~/Library/Group\ Containers/group.com.apple.fskit.settings/enabledModules.plist
plutil -insert 0 -string com.stokaro.arcforge.probe.mount.fs "$P"
sudo killall fskitd; killall fskit_agent
mkdir -p /tmp/m && mount -F -t arcforgefs -o rdonly FIXTURES/small.zip /tmp/m
```

The `enabledModules.plist` edit stands in for the switch. A module signed
without the restricted entitlement also started with AMFI enforcing (SIP still
disabled), once the plist named it. Neither change is something a product can
ask of its users; the report explains what a team-signed build needs instead.

```sh
python3 -I measure.py FIXTURES RESULTS mount finder spotlight change eject sandbox
python3 -I finder_listing.py FIXTURES/big.zip /tmp/long many RESULTS/long 900 200000
```

`measure.py` drives Finder with AppleScript and System Events and takes
screenshots, so the Terminal of the virtual machine needs Automation and
Accessibility access. Delete the clone afterwards.
