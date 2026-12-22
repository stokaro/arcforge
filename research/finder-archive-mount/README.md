# Open an archive as a folder in Finder

This is the research for issue #879: can ArcForge show an archive as a folder in
Finder, with which macOS mechanism, in which editions, and at what cost. It
covers FSKit, File Provider, a loopback network volume, macFUSE and FUSE-T, and
Finder Sync. A read-only FSKit prototype for ZIP, TAR and TAR.GZ ran in a
disposable macOS 26.6.2 virtual machine. Its source and run instructions are on
the `probe/finder-archive-mount` branch under
`research/finder-archive-mount/fskit-probe/`. That branch is not merged.

Sources were checked and measurements taken on 2026-12-19. Three days later
the [decision on the volume](../../docs/decisions/finder-archive-volume.md)
replaced the recommendation below for the direct download and the free build:
they serve the archive as a read-only disk image. FSKit remains the way for the
App Store editions.

## Summary

FSKit is the only mechanism that gives a real read-only volume, opened by
Finder like a disk, without a kernel extension and without copying the
archive's contents. The prototype mounts a ZIP, TAR or TAR.GZ with 100,000
entries in 0.23 to 0.43 seconds, shows it in Finder 0.75 seconds after Open
With, and reads any small member in under 11 milliseconds, including
the last member of a 237 MB TAR inside a gzip stream.

Four things limit it:

- The module needs the `com.apple.developer.fskit.fsmodule` entitlement. It is
  restricted: it needs a provisioning profile from a paid team. Apple lists the
  FSKit Module capability for App Store and Developer ID distribution, so third
  parties get it, but a personal team and ad hoc signing do not. The free
  GitHub build cannot use FSKit on a normal Mac. The prototype ran only after
  AMFI was relaxed and a private FSKit settings file was edited in the virtual
  machine.
- On macOS 26 the only way to mount is `/sbin/mount -F`. A sandboxed
  application cannot run it: the sandbox denies the child process the FSKit
  service. macOS 27 adds `FSClient.mountSingleVolume`, which needs a second
  entitlement, `com.apple.developer.fskit.mount`. The App Store editions can
  offer the feature on macOS 27 only.
- Finder is slow with big folders on an FSKit volume. It lists the same folder
  about nine times before it shows it: a folder of 100,000 entries took 245
  seconds to appear, 30,000 entries 15 to 30 seconds, 10,000 entries under 15
  seconds. The module returns the 100,000 entries with attributes in 1.8
  seconds when a program asks for them once. The same folder on APFS appears
  in under 2 seconds.
- Finder keeps a big folder open while it works, so the volume cannot be
  ejected until it is done, and an archive rewritten in place while mounted
  returns wrong (empty) data for members not read before. Both need handling
  in a product.

File Provider works in the App Store today (ZipMounter has mounted archives
this way since December 2024), but Finder waits for the whole listing of a
folder, every entry becomes a placeholder on disk, and every domain stays in
the sidebar until it is removed. A loopback NFS or SMB server needs no
entitlement and works with ad hoc signing, but the sandbox blocks NFS and
WebDAV mounts, and a network volume brings `._` files, server-down dialogs and
a documented deadlock risk. macFUSE cannot ship in the App Store and needs a
paid license to bundle. Finder Sync cannot provide folder contents at all.

The recommendation is FSKit, read-only. First in the direct-download paid
edition on macOS 26.4 and later, then in the App Store editions on macOS 27
with `mountSingleVolume`. The free GitHub build reports the command as
unavailable and keeps ArcForge's own browser and extraction. The full
[recommendation](#recommendation) and [task list](#follow-up-tasks) are at the
end.

## Editions and entitlements

ArcForge ships in four macOS editions ([distribution decision](../../docs/decisions/macos-distribution.md),
[build variants](../../docs/decisions/build-variants.md)): ArcForge in the Mac
App Store (paid, sandboxed), ArcForge Unpacker Free in the Mac App Store
(sandboxed, ZIP and TAR.GZ only), the paid direct download (Developer ID,
notarized, not sandboxed), and the free GitHub build (ad hoc, not notarized).

| Mechanism | App Store editions | Direct download | Free GitHub build | Entitlements | Granted to third parties |
| --- | --- | --- | --- | --- | --- |
| FSKit on macOS 26.4+ | No: the sandboxed application cannot mount (measured) | Yes: the application runs `/sbin/mount` | No: AMFI refuses the module and the switch stays off (measured) | `com.apple.developer.fskit.fsmodule` and App Sandbox for the module | Yes, with a paid team; not personal teams |
| FSKit on macOS 27 | Yes, with `FSClient.mountSingleVolume` | Yes | No | Also `com.apple.developer.fskit.mount` for the application | Yes for the store per an Apple engineer; not in the capability table |
| File Provider | Yes (ZipMounter, Mountain Duck) | Yes | Not dependable: reports conflict | None specific. Sandboxed extension, team-prefixed App Group | Nothing to grant |
| Loopback NFS, SMB or WebDAV | NFS and WebDAV mounts denied by the sandbox on 26.x; SMB reported to work | Yes | Yes | `network.server` and `network.client` when sandboxed | Nothing to grant |
| macFUSE | No | Kernel backend needs Recovery and reduced security; FSKit backend does not | As direct, without notarization | None from Apple | Paid macFUSE license to bundle with commercial software |
| FUSE-T | Vendor says yes; not checked against the sandbox NFS denial | Yes | Yes | Network only | Commercial license |
| Finder Sync | Cannot show contents | Cannot show contents | Cannot show contents | None | Not applicable |

## FSKit

### What it is

FSKit runs a file system as an app extension in user space. The kernel sends
file system calls to the extension over XPC. Apple's overview says the module
is an app extension, compatible with Mac App Store distribution, and that only
`FSUnaryFileSystem` (one resource, one volume) is supported
([FSKit](https://developer.apple.com/documentation/fskit)). The versions that
matter:

- macOS 15.4: FSKit with block device resources.
- macOS 26.0: `FSPathURLResource` and `FSGenericURLResource`. A path resource
  gives the module a security-scoped URL to a file, so a module can serve an
  archive without a block device
  ([FSPathURLResource](https://developer.apple.com/documentation/fskit/fspathurlresource)).
  An Apple engineer confirmed that the security scope reaches the sandboxed
  module intact and called it the recommended way to give it access
  ([861753](https://developer.apple.com/forums/thread/861753)).
- macOS 26.4: `FSVolume.requestedMountOptions` with `.readOnly`
  ([MountOptions](https://developer.apple.com/documentation/fskit/fsvolume/mountoptions)).
  The prototype uses it, so it needs 26.4.
- macOS 27.0: `FSClient.mountSingleVolume(resource:bundleID:options:)`, which
  needs `com.apple.developer.fskit.mount`, mounts in `/Volumes`, and can mount
  only modules visible to the caller
  ([mountSingleVolume](https://developer.apple.com/documentation/fskit/fsclient/mountsinglevolume(resource:bundleid:options:completionhandler:))).
  Also `FSClient.openFileSystemExtensionsSettings()`, a kernel data cache
  handler, and handler protocols in place of the operations protocols
  ([FSKit changes in the macOS 27 SDK](https://miniswift.run/whats-new/fskit/)).

macOS 26.6 already ships three FSKit modules: `msdos`, `exfat` and an FTP
module (`com.apple.fskit.ftp`), as `FSClient.installedExtensions` showed in the
virtual machine.

### Module, signing and the user's switch

The module is an ExtensionKit extension inside the application
(`Contents/Extensions/*.appex`, extension point `com.apple.fskit.fsmodule`). It
must be sandboxed and carry `com.apple.developer.fskit.fsmodule`.

- Apple's capability table lists "FSKit Module" for Apple Developer Program
  (App Store) and Developer ID distribution, and not for the free Apple
  Developer membership
  ([supported capabilities](https://developer.apple.com/help/account/reference/supported-capabilities-macos)).
- A developer on macOS 27.2 found that AMFI refuses an ad hoc module with this
  entitlement and that a personal team cannot add the capability
  ("Personal development teams [...] do not support the FSKit Module
  capability") ([apps-in-drive #36](https://github.com/grintzdel/apps-in-drive/issues/36)).
  Another report saw the same refusal on 27.0.1
  ([NTFSDriver #5](https://github.com/TeaganRicardo/NTFSDriver/issues/5)).
- Asked whether both FSKit entitlements, for the module and for mounting, are
  available for Mac App Store distribution, an Apple engineer answered "Yes"
  ([860680](https://developer.apple.com/forums/thread/860680)). The forum
  refused automated reads on 2026-12-19, so this comes from a search-engine
  excerpt of the thread, not from the page itself.
- `com.apple.developer.fskit.mount` is not in the capability table. Projects
  that use `mountSingleVolume` put it in the host application's signature and
  provisioning profile
  ([xntfs macOS 27 notes](https://github.com/HuanchuanTech/xntfs/blob/main/docs/macos27-support.md),
  [fskit-nio-adapter 0.2.0](https://github.com/cryptomator/fskit-nio-adapter/releases/tag/0.2.0)).
  Whether a team gets it with the FSKit capability or by a request stays open
  until the team exists.
- The user enables the module once in System Settings > General > Login Items
  & Extensions, under the application or under File System Extensions
  ([sidemount](https://sidemount.app/blog/fskit-macos-26)). Until then `mount`
  fails with "Module ... is disabled!". macOS 26 has no API to open that pane.
  macOS 27 adds `openFileSystemExtensionsSettings()`.
- A re-signed development build may need to be enabled again, and stale
  LaunchServices records can make `mount` fail with "File system named ... not
  found" ([GHFS notes](https://github.com/indragiek/GHFS/blob/main/FSKIT.md),
  [804432](https://developer.apple.com/forums/thread/804432)).

What the prototype showed with no team. The virtual machine ran macOS 26.6.2
with SIP disabled. The module and application were signed ad hoc.

1. Stock AMFI, module with the entitlement. The module registers: `pluginkit`
   lists it, and System Settings shows "Archive Mount Probe, FSKit Modules".
   The switch in the sheet does not stay on, and `fskitd` logs "did not find
   team ID" each time. `FSClient.installedExtensions` does not list the module.
   `mount` stops with "Module com.stokaro.arcforge.probe.mount.fs is
   disabled!" (exit 69).
2. Same, plus the bundle ID written by hand into the FSKit settings file
   (`~/Library/Group Containers/group.com.apple.fskit.settings/enabledModules.plist`)
   and the FSKit daemons restarted. `mount` gets further and stops when AMFI
   refuses to start the module: "The file is adhoc signed but contains
   restricted entitlements" (-424), "Code has restricted entitlements, but the
   validation of its code signature failed".
3. Same, plus the boot argument `amfi_get_out_of_my_way=1`. The module starts
   and the volume mounts in 0.15 seconds. All measurements below come from this
   state. The switch in System Settings still shows off.
4. Stock AMFI again, the settings file still edited, and the module re-signed
   ad hoc without the restricted entitlement (App Sandbox only). The module
   starts and serves the volume correctly. The kernel logs "AppleLIFSUserClient
   failed MACF" for it, which did not stop it.

So in this virtual machine the entitlement check is what AMFI enforces, and
the user's switch is what the team ID gates. Step 4 is not a product path: it
depends on editing a private system file, which a user cannot do through any
supported interface, was tried only with SIP disabled, and would put a module
outside Apple's documented rules. For the free GitHub build the answer is no.

![The FSKit module switch for the ad hoc build stays off](screenshots/settings-fskit-module.png)

### Mount and unmount flows

macOS 26. DiskArbitration handles only block devices. Apple's answer for a
module that serves a file is to run `/sbin/mount -F -t <short name> <file>
<folder>` from the application. An Apple engineer called that "exactly what
I'd do" for an application that opens a document type, and noted that the
FSKit read path is not yet optimized (FSKit used 100 to 150 percent CPU where
macFUSE used 40 percent in the reporter's test)
([799283](https://developer.apple.com/forums/thread/799283)). The same
developer reported that the App Sandbox forbids running `mount`, and the Apple
engineer agreed that a mount API that works in the sandbox is needed. The
prototype confirms it: the sandboxed build of the host application runs
`/sbin/mount`, which fails with "Couldn't communicate with a helper
application", and the kernel logs `Sandbox: mount deny(1) mach-lookup
com.apple.filesystems.fskitd.livefs`. The same command from the application
without the sandbox mounts in 0.12 seconds.

macOS 27. A sandboxed application with `com.apple.developer.fskit.mount` calls
`FSClient.mountSingleVolume`. The system chooses the mount point in
`/Volumes`. An Apple engineer said unmounting needs no special API
([861231](https://developer.apple.com/forums/thread/861231), search excerpt).
This flow was not run: it needs macOS 27 and the entitlement.

The flow the prototype ran (the direct-download shape):

1. The user opens an archive with the host application from Finder (Open
   With; the probe registers ZIP, TAR and TAR.GZ with the Alternate rank), or
   uses a command inside the application. In ArcForge this would be a command
   such as File > Open as Folder in Finder and, if the user chooses it, the
   double-click behavior for archive types.
2. The application creates a folder under its temporary folder and runs
   `/sbin/mount -F -t arcforgefs -o rdonly,nosuid,nodev ARCHIVE FOLDER`.
3. FSKit starts one module process for the volume. The module opens the archive
   through the security-scoped URL, reads its directory, and returns the
   volume.
4. The application opens the folder in Finder. A disk icon with the archive's
   name appears on the Desktop. A volume mounted outside `/Volumes` does not
   appear under Locations in the sidebar.

From `open -a` with a 23 MB TAR.GZ of 100,007 entries to the first Finder
window took 0.75 seconds; the mount took 0.44 seconds of that.

![A TAR.GZ opened through the host application](screenshots/open-with-tar-gz.png)

Unmounting, measured on the small fixture:

| How | Time | Result |
| --- | --- | --- |
| `umount` | 0.01 s | Unmounted; the module process exits |
| `diskutil unmount` | 0.25 s | Unmounted |
| Finder eject (AppleScript, as the eject button) | 0.10 s | Unmounted |
| `umount` while a program has a member open | at once | `Resource busy`; stays mounted |
| Any of the above while Finder still lists a 100,000-entry folder | at once | `Resource busy`; Finder says it is using the disk |
| `diskutil unmount force` | 0.13 s | Unmounted, even when busy |

After Finder had listed the 100,000-entry folder, `lsof` showed Finder holding
that folder open twice and Spotlight's `mds` holding the root. The eject alert
reads "The disk "big" couldn't be ejected because the Finder is using it."
Closing the window did not release it while Finder was still reading. With the
small fixture, closing the Finder window was enough. Logout and restart with a
volume mounted were not tested.

![Finder refuses to eject a volume it is still listing](screenshots/eject-finder-busy.png)

### Behavior when the archive changes or moves

The module holds an open descriptor of the archive from mount to unmount. The
probe changed the archive after one member had been read through the mount:

| Change while mounted | Member read before | Member not read before | Listing |
| --- | --- | --- | --- |
| Renamed or moved on the same volume | Correct | Correct | Unchanged |
| Deleted | Correct | Correct | Unchanged |
| Replaced by renaming another file over it (a safe save) | Correct, old content | Correct, old content | Old listing |
| Overwritten in place by another archive | Correct (kernel cache) | **Empty, no error** | Old listing |
| Truncated to zero | Correct (kernel cache) | **Empty, no error** | Old listing |

Moves, deletion and safe saves are harmless because the old file stays open.
Writing into the same file is not: the module reads beyond the new end of file
and returns no data, and the program sees a member of the listed size whose
content is empty. A product module must check the archive's size and
modification time (or the entry's CRC) on each read, fail with `EIO` when they
changed, and let the host application offer to mount the new version.
ArcForge's own Save writes a new file and renames it, so it does not cause
this; other tools might.

### What the prototype does

- ZIP: the central directory with ZIP64, Unicode path fields, CP437 names,
  extended times and Unix modes. Stored members are read in place. Deflated
  members up to 1 MiB are inflated in memory when first read. Larger ones are
  inflated forward into an unlinked file in the module's temporary folder, only
  as far as reads have reached.
- TAR: ustar, GNU long names, pax names, sizes and times; hard links as copies.
  Members are read in place.
- TAR.GZ: one decoding pass at mount time records an access point every 4 MiB
  of output with a 32 KiB window (the zran method of zlib). A read starts from
  the nearest access point or from a decoder already positioned before it, so
  a member at the end of the stream costs at most 4 MiB of decoding.
- All writes, creations, renames, deletions and attribute changes return
  `EROFS`. Encrypted ZIP members are listed with mode 000 and return `EACCES`.

## Speed

Virtual machine: macOS 26.6.2, 6 virtual CPUs, 12 GB, on an Apple M5 Pro host.
Fixtures from `make_fixtures.py`: 100,000 small text files in one folder
(`many/`), one 128 MiB text file (`large/large.bin`) and two marker files, as
ZIP (36 MB, deflate), TAR (237 MB) and TAR.GZ (23 MB). Each figure is one run.

Mount and command-line access:

| Step | ZIP | TAR | TAR.GZ |
| --- | --- | --- | --- |
| `mount` (small fixture, 34 entries) | 0.07 s | 0.06 s | 0.05 s |
| `mount` (100,007 entries) | 0.23 s | 0.30 s | 0.43 s |
| of which reading the directory in the module | 0.19 s | 0.21 s | 0.29 s (one gzip pass, 53 access points) |
| `ls -f many` (names only) | 0.17 s | 0.17 s | 0.17 s |
| `find` over the whole volume | 0.15 s | 0.18 s | 0.18 s |
| Listing `many` with five attributes (`getattrlistbulk`) | 1.8 s | not run | not run |
| `ls -l many`, first time / again | 18.8 s / 7.4 s | 19.2 s / 8.6 s | 23.3 s / 9.5 s |
| Read the last small member | 6 ms | 7 ms | 10 ms |
| Read the 128 MiB member, first time | 0.19 s | 0.08 s | 0.09 s |
| Read it again (kernel cache) | 0.03 s | 0.02 s | 0.02 s |
| Read 1,000 small members spread over the folder | 0.36 s | 0.41 s | 0.33 s |
| Read and hash all 100,003 files | 29 s | 34 s | 29 s |

`ls -l` is slow because it asks for each entry separately, and each request
is a round trip to the module. A listing that asks for attributes in bulk
returns all 100,000 entries in 1.8 seconds. Reading every member of the
TAR.GZ in path order decoded 343 MB of the 237 MB stream (1.45 times) thanks to
the access points. Without them each member would start from the beginning.

Time until Finder shows a folder (list view, window opened by AppleScript):

| Folder | Rows shown | Entries returned to Finder, as passes over the folder |
| --- | --- | --- |
| Volume root, 4 entries | at once (0.4 s) | 1 |
| 1,000 entries | under 5 s | 2.5 |
| 5,000 entries | under 5 s | 6.4 |
| 10,000 entries | under 15 s | 7.1 by 15 s |
| 30,000 entries | 15 to 30 s | 8.7 |
| 100,000 entries | 245 s | 8.9 |
| 100,000 entries on APFS in the same machine | under 2 s | not measured |

The pattern was the same each time. Finder lists the folder several times,
slower each pass (about 13,000 entries per second at first, under 2,000 at the
end), and
only then looks up every entry twice (200,000 lookups for 100,000 entries).
The rows appear when those lookups finish. Until then the window shows
"Loading…" and empty rows. Memory in the module stayed under 70 MB. The cause
of the repeated passes was not found: the module answers each pass correctly,
and the same module serves a single bulk listing in 1.8 seconds. It is the
main open question for FSKit, to check on macOS 27 and report to Apple.

![Finder shows "Loading…" for a folder of 30,000 entries](screenshots/finder-30k-loading.png)

![The 100,000 entries after 245 seconds](screenshots/finder-100k-zip.png)

Reading one member of a solid archive. ArcForge's command line on the host
(macOS 27.2.1, Apple M3 Pro), `afc extract ARCHIVE -o NEW --include PATH`, on
the same 100,007 entries. Each time includes opening the archive and reading
its directory, which alone takes 0.16 s (7z), 0.19 s (RAR), 0.45 s (TAR.GZ)
and 0.48 s (ZIP).

| Archive | First member | Member in the middle | Last member |
| --- | --- | --- | --- |
| ZIP | 0.74 s | 0.74 s | 0.73 s |
| TAR.GZ | 0.47 s | 0.49 s | 0.71 s |
| Solid 7z, LZMA2, one 141 MB block (18 MB file) | 0.30 s | 0.82 s | 0.86 s |
| Solid RAR 5, 4 MiB dictionary (28 MB file) | 0.23 s | 0.43 s | 0.60 s |

In a mounted volume the directory is read once at mount time, so a member of
a ZIP, TAR or TAR.GZ costs milliseconds (table above). A member of a solid 7z
or RAR can be decoded only from the start of its block: 0.7 seconds here for
the last member of a 141 MB block, and proportionally more for multi-gigabyte
blocks. Finder makes that worse, because it reads many members in a row
(thumbnails, Quick Look, copies), and each cold read would start the block
again. A mounted solid archive therefore needs a decoded-block cache on disk:
decode the block once, forward, into a cache file, and serve later reads from
it. Reads in Finder have no progress and no Cancel, so a large solid block
should be decoded with ArcForge's own progress window before the volume is
handed to Finder, or the mount should be offered only for blocks below a size
limit.

## Memory and disk use

- Memory: the module serving the small fixture used 15.6 MB. With 100,007
  entries it used 52 to 54 MB after mounting and 66 to 70 MB after Finder
  listed `many` and after the reads above, about 370 bytes per entry in this
  Swift prototype. After a program read all 100,003 members, the peak was
  102 MB (ZIP) and 89 MB (TAR.GZ). The TAR.GZ access points take 1.7 MB.
  Each mounted volume runs in its own module process.
- Kernel cache: the kernel keeps file data of an FSKit volume in its buffer
  cache. A second read of the 128 MiB member took 0.02 to 0.03 seconds and did
  not reach the module.
- Disk: deflated ZIP members over 1 MiB are decoded into an unlinked file in
  the module's container (`~/Library/Containers/<module ID>/Data/tmp/`). After
  reading `large.bin` the cache held 134,217,728 bytes. FSKit kept every item
  the system had looked up alive until unmount (100,008 live items after the
  listing, no reclaims), so a cache tied to the item's lifetime is never freed
  while mounted. A product needs a cache with its own budget and eviction, and
  it must keep the 256 MiB free-space reserve that extraction keeps. The
  unlinked files disappear when the module exits, also after a crash. TAR and
  TAR.GZ need no disk cache.
- The volume reports a size of 135 MiB (the uncompressed total), 0 bytes free
  and 100,000 files, so Finder shows it as full.

## What Finder and the system do on their own

Counters in the module recorded every request on the small fixture while
Finder showed the root in icon view, a folder with a PNG, and Quick Look of a
Markdown file.

- `.DS_Store` and `._` files. Finder looked up `.DS_Store` (3 times) and
  `._<name>` for every item it showed, and `.localized`, `.hidden` and
  `.fseventsd`. None of these exist. No write reached the module: the kernel
  refuses writes on a read-only mount before they reach FSKit, so nothing is
  created and nothing has to be refused visibly. When a program read all
  100,000 members of the big fixture, the module also saw one `._<name>`
  lookup per member.
- Extended attributes. Finder asked for `com.apple.FinderInfo` (212 times),
  `com.apple.metadata:_kMDItemUserTags` (204), `com.apple.ResourceFork` (100),
  `com.apple.TextEncoding`, `com.apple.quarantine` and
  `com.apple.LaunchServices.OpenWith`. The volume answers only the quarantine
  value. Tags and Finder colors cannot be set on a read-only volume.
- Thumbnails and Quick Look. Finder read the content of the files it showed to
  draw their icons: 65 bytes of two text files and all 7,855 bytes of
  `pattern.png`. Quick Look of `Guide.md` read 520 bytes. Quick Look also
  looked up `.ql_disablethumbnails` and `.ql_disablecache` at the root. A
  module can answer those names to stop thumbnails, for example for solid
  archives, where each thumbnail means decoding.
- Spotlight. `mds` keeps the volume's root open and looks up
  `.metadata_never_index`, `.metadata_never_index_unless_rootfs`,
  `.metadata_direct_scope_only` and `.Spotlight-V100`. `mdutil -s` reports an
  unknown indexing state. In the 60 seconds after mounting the 100,000-entry
  ZIP, Spotlight read no file content and listed no folder, and `mdfind` found
  nothing on the volume. Answering `.metadata_never_index` should keep it that
  way on other versions; that was not tested.
- Volume type checks. Finder looked up `System`, `Windows` and `DCIM` at the
  root.
- Time Machine. `tmutil isexcluded` reports the volume as excluded, but both
  mount locations used here (under `/tmp` and the per-user temporary folder)
  are excluded anyway. A macOS 27 mount in `/Volumes` was not tested.
- Quick Look, thumbnails and copies work: Finder showed the PNG thumbnail and
  previewed the Markdown file.

![Finder draws a thumbnail from a member of the mounted ZIP](screenshots/finder-thumbnails.png)

![Quick Look of a member of the mounted ZIP](screenshots/finder-quick-look.png)

## Names and safety

The prototype applies the rules of ArcForge's extraction, so a mount never
shows a name that extraction would refuse:

- An entry with a `..` component or a NUL byte is hidden. A leading `/` is
  dropped. Names longer than 255 bytes are hidden.
- A symbolic link that points outside the archive (absolute, or climbing above
  the root) is hidden. Links inside the archive work.
- Two entries with the same path: the first is shown.
- Names that differ only in case are both shown, because the volume is
  case-sensitive. NFC and NFD forms of one name are both shown. Finder looked
  up `München.txt` in NFD form and missed it, because the ZIP stored the NFC
  form. A product module should match names regardless of Unicode
  normalization, as APFS does, and decide how to present case collisions
  (both visible, as here, is what extraction into a case-sensitive folder
  would give).
- Every item carries the archive's `com.apple.quarantine` value, so an
  application opened from the volume gets the same Gatekeeper check as one
  extracted from a downloaded archive. The volume is mounted `nosuid,nodev`.
- Encrypted members are visible and unreadable (`EACCES`). A module cannot
  show a password prompt. The host application would ask before mounting and
  pass the key to the module; FSKit modules cannot join an App Group, and mount
  options are visible to other processes, so the channel needs design.
- Nested archives are ordinary files in the volume. Opening one with ArcForge
  could mount it as a second volume from its path inside the first; that was
  not tested.

The small fixtures check these rules: `verify_mount.py` found no differences
for the ZIP (17 checked entries, 34 visible) and for the TAR and TAR.GZ (15
checked, 32 visible). Every member of the 100,000-entry fixtures read back
with the right SHA-256 through the mount.

![The small ZIP fixture as a volume](screenshots/finder-small-zip.png)

## Writing

The prototype is read-only, and the recommendation is to stay read-only.
Writing through a mount means turning Finder's file operations (safe saves
through a temporary name, `.DS_Store`, `._` files, partial writes, renames of
open files) into a new archive. A crash or a full disk while the volume is
mounted would need the same guarantees as Save in ArcForge: stage, verify,
publish atomically, keep Undo. None of that maps to single file system calls.
The volume can offer "Open in ArcForge" for edits, which already has staged
edits with Undo and Save As.

## File Provider

File Provider (`NSFileProviderReplicatedExtension`, macOS 11+) is the mechanism
of iCloud Drive and Dropbox. One domain is one Finder location; the system
asks the extension to list a folder when it is opened and to fetch a file when
it is read, and keeps dataless placeholders on disk
([sample](https://developer.apple.com/documentation/fileprovider/synchronizing-files-using-file-provider-extensions),
[WWDC21 10182](https://developer.apple.com/videos/play/wwdc2021/10182/)).
Partial reads exist since macOS 12.3, but reading through file coordination or
cloning fetches the whole file
([partial content](https://developer.apple.com/documentation/fileprovider/nsfileproviderpartialcontentfetching)).

- Editions. There is no special File Provider entitlement ("is never a
  capability", Apple, January 2026,
  [812176](https://developer.apple.com/forums/thread/812176)). The extension
  must be sandboxed and needs a team-prefixed App Group
  ([702971](https://developer.apple.com/forums/thread/702971),
  [721701](https://developer.apple.com/forums/thread/721701)). It works in the
  App Store: ZipMounter 1.4 (December 2024) "Mount the archives via File
  Provider" ([ZipMounter](https://apps.apple.com/us/app/zipmounter/id1315374401?mt=12)),
  and Mountain Duck's integrated mode
  ([Mountain Duck](https://apps.apple.com/app/id1024974133)). It works with
  Developer ID (Dropbox, ExpanDrive). With ad hoc signing the reports conflict:
  one project registered a domain ad hoc on the macOS 27 beta
  ([S3Workbench #41](https://github.com/romainfrezier/S3Workbench/issues/41)),
  another saw the extension not load on 14.4
  ([oink #28](https://github.com/oinkvm/oink/issues/28)). The user may have to
  enable the extension in Login Items & Extensions, and there is no API to
  check that before adding a domain
  ([812279](https://developer.apple.com/forums/thread/812279)).
- Mount and unmount. A domain is added and removed by the application. It
  lives in `~/Library/CloudStorage` and in the sidebar as "App - Domain", has
  no eject button (ZipMounter added its own eject command), survives restarts,
  and is left behind when the application is deleted until the user removes it
  ([737617](https://developer.apple.com/forums/thread/737617),
  [858081](https://developer.apple.com/forums/thread/858081)).
- Speed. "When a directory is browsed for the first time in Finder, Finder will
  wait until the directory is downloaded on disk", that is, until the whole
  listing has been enumerated and placed on disk
  ([720366](https://developer.apple.com/forums/thread/720366)). Developers
  report 20 to 30 seconds for 2,000 files and minutes for several thousand
  ([742933](https://developer.apple.com/forums/thread/742933)). No figure for
  100,000 entries was found; each one would become an on-disk placeholder
  first. This was not measured here.
- Side effects. Items show cloud badges. The working set is indexed by
  Spotlight
  ([content](https://developer.apple.com/documentation/fileprovider/defining-your-file-provider-s-content)).
  Thumbnails can come from the extension without fetching content
  ([thumbnailing](https://developer.apple.com/documentation/fileprovider/nsfileproviderthumbnailing)).
  Dataless files are not backed up by Time Machine; fetched ones are
  ([Eclectic Light](https://eclecticlight.co/2024/07/05/how-time-machine-backs-up-icloud-drive-in-sonoma/)).
  Fetched files take disk space until the system evicts them.
- Writing. Writes arrive as create, modify and delete calls with completion
  handlers; read-only is possible through item capabilities
  ([capabilities](https://developer.apple.com/documentation/fileprovider/nsfileprovideritemcapabilities)).
  On macOS 26 on Intel, dragging read-only items out failed until 26.5
  ([805882](https://developer.apple.com/forums/thread/805882)).

File Provider is a cloud drive in Finder's eyes. For archives it means a
sidebar entry per archive, cloud badges, a placeholder per entry, and a long
wait on big folders. It is the fallback for the App Store editions on macOS 26
only if the owner wants the feature there before macOS 27.

## Loopback network volume

The application runs a small NFS, SMB or WebDAV server on 127.0.0.1 and mounts
it with `NetFSMountURLAsync` and `kNetFSAllowLoopbackKey` (NetFS header), or
with `mount_nfs`. FUSE-T works this way with a local NFSv4 server
([FUSE-T](https://github.com/macos-fuse-t/fuse-t)), as does `rclone nfsmount`
([rclone](https://rclone.org/commands/rclone_nfsmount/)) and Mountain Duck's
older modes ([Cyberduck blog](https://blog.cyberduck.io/2025/08/12/integrated-connect-mode/)).
The issue's guess that ZipMounter works this way is out of date: it moved to
File Provider in version 1.4.

- Editions. Without the sandbox it needs no entitlement, so it works in the
  direct-download and free builds. In the sandbox, mounting NFS into the
  container fails on 26.2 with "deny(1) file-mount", which an Apple engineer
  called a sandbox violation specific to NFS
  ([817611](https://developer.apple.com/forums/thread/817611)), and WebDAV
  fails the same way while SMB and AFP work
  ([773701](https://developer.apple.com/forums/thread/773701)). Both are filed
  as bugs. The App Store rules forbid processes that keep running after the
  user quits without consent (guideline 2.4.5).
- Mount and unmount. The volume behaves as a network share: Finder ejects it,
  and if the server stalls the system shows "server connections interrupted"
  unless the mount is soft and muted (`mount_nfs` options `soft`,
  `deadtimeout`, `mutejukebox`). `mount_nfs(8)` warns: "An NFS server
  shouldn't loopback-mount its own exported file systems because it's
  fundamentally prone to deadlock." A 2026 report shows processes hanging in
  the NFSv4.1 client, unkillable, with `umount -f` blocking too
  ([843771](https://developer.apple.com/forums/thread/843771)).
- Speed. The NFS client caches attributes (5 to 60 seconds by default), and
  Finder sends many requests per file over WebDAV
  ([sabre/dav](https://sabre.io/dav/clients/finder/)). No figures for 100,000
  entries were found.
- Side effects. NFSv4 on macOS stores extended attributes as `._` files by
  default (`nfs(5)`), so Finder's metadata becomes `._` traffic. Spotlight does
  not index network volumes, which helps here. Other applications reading the
  volume may need the "Network Volumes" privacy permission.
- Writing. Possible over NFS. WebDAV without locks is forced read-only.

It is the only mechanism that works in the free GitHub build, at the cost of
writing and maintaining a network file server in ArcForge and of the hang risks
above. It is not recommended now.

## macFUSE and FUSE-T

macFUSE 5.5.0 (17 October 2026) has a kernel backend and an FSKit backend;
5.5.0 added read-only FSKit mounts on 26.4 and later and a data corruption
mitigation on 26 and 27 ([macFUSE releases](https://github.com/macfuse/macfuse/releases),
[backends](https://github.com/macfuse/macfuse/wiki/FUSE-Backends)). The kernel
backend needs an administrator install, Recovery, reduced security and a
restart on Apple silicon; the FSKit backend needs none of that
([getting started](https://github.com/macfuse/macfuse/wiki/Getting-Started)).
Bundling macFUSE with commercial software needs written permission and a paid
license ([license](https://github.com/macfuse/macfuse/blob/master/LICENSE.txt),
[open source status](https://github.com/macfuse/macfuse/wiki/Open-Source-Status)).
The App Store forbids kernel extensions and installers that put code in shared
locations (guideline 2.4.5), so it cannot ship there. FUSE-T needs no kernel
extension (NFS, SMB or FSKit backends) and has a commercial license
([license](https://raw.githubusercontent.com/macos-fuse-t/fuse-t/main/License.txt)).

For comparison of archive mounts on FUSE: ratarmount reports a 15 minute first
index of a 124 GB TAR with 1.26 million files, then 2 ms per file read against
250 ms for archivemount ([ratarmount](https://github.com/mxmlnkn/ratarmount)).
The design choice there (an index of members plus seek points in compressed
streams) is the one the prototype uses for TAR.GZ. Neither macFUSE nor FUSE-T
adds anything for ArcForge that FSKit does not, and both add a third-party
install or license.

## Finder Sync

A Finder Sync extension badges and labels items in folders it monitors, adds a
toolbar button and a context menu, and nothing else: "Finder Sync doesn't add
features to a host app", and it "does not provide support for syncing the
files" ([Finder Sync](https://developer.apple.com/documentation/findersync),
[programming guide](https://developer.apple.com/library/archive/documentation/General/Conceptual/ExtensibilityPG/Finder.html)).
No call returns the contents of a folder. It cannot show an archive as a
folder. It could add an "Open as Folder" menu item for archives in watched
folders, which Finder Services and the Open With menu already cover.

## Other routes

- Disk images. `hdiutil` can attach a read-only image from an `http://` URL and
  reads it in chunks, so serving a synthesized HFS+ or ISO image of an archive
  over a local HTTP server is possible in theory. It means building a file
  system image on the fly; no project doing this was found. Converting the
  archive to a real DMG is a full extraction. Measured later and
  [chosen](../../docs/decisions/finder-archive-volume.md#which-volume), with
  `diskutil image attach` instead of `hdiutil`.
- macOS 27 DiskImageKit is for Virtualization disk images, not for mounting
  archives ([macOS 27 release notes](https://developer.apple.com/documentation/macos-release-notes/macos-27-release-notes)).
- Extract to a temporary folder and open it in Finder. It works in every
  edition today with ArcForge's extraction, but it is the full extraction the
  issue wants to avoid, and changes in that folder go nowhere.

## Recommendation

Build the Finder volume on FSKit, read-only, and keep every edition's
capability state truthful:

1. Direct-download paid edition, macOS 26.4 and later: the application mounts
   with `/sbin/mount -F` into a folder it owns, opens Finder, tracks its
   volumes and unmounts them when they are no longer used and at quit. This
   needs the paid team (#640) with the FSKit Module capability and a
   Developer ID provisioning profile for the module.
2. App Store editions, macOS 27 and later: the same module, mounted with
   `FSClient.mountSingleVolume` and `com.apple.developer.fskit.mount`, into
   `/Volumes`. On macOS 26 the command is shown as unavailable with the reason.
   ArcForge Unpacker Free offers it for ZIP and TAR.GZ, its two formats.
3. Free GitHub build: no volume. The command is shown as unavailable with the
   reason, and ArcForge's own browser and extraction stay the way to look
   inside an archive.
4. Formats in this order: ZIP and TAR (members in place), TAR.GZ and other
   single-stream TARs (access points), then non-solid 7z and RAR, then solid
   7z and RAR with a decoded-block cache and a size limit or a prepared mount.
5. Before shipping, find the cause of Finder's repeated listing of big folders
   on macOS 26.x and 27.x and report it to Apple with the probe. Until then,
   the feature is fine for archives whose folders hold up to a few thousand
   entries, and a warning or a fallback to ArcForge's browser is needed above
   that.

The module should be the Rust core behind a thin Swift extension: the index,
name rules, readers and caches come from `crates/core` through the C library,
so the volume shows exactly what ArcForge's browser and extraction show. The
Swift readers in the prototype are only for measurement.

## Follow-up tasks

- **Get the FSKit capabilities for the team.** After #640, add FSKit Module to
  the App IDs of the module and host application, and find out how
  `com.apple.developer.fskit.mount` is granted.
- **Expose a mount index from the core.** Give `crates/core` an API with a
  stable entry ID, parent, name, kind, size, times, mode and link target for
  every visible entry, with the extraction name rules applied, and export it
  through the C library.
- **Add positioned reads to the core readers.** Read a byte range of a member
  without extracting it: in place for stored ZIP and TAR, forward decoding for
  deflate, access points for gzip, bzip2, xz and zstd TAR streams.
- **Cache decoded data with a budget.** Keep decoded members and solid blocks
  in a cache folder with its own size limit, eviction and the 256 MiB
  free-space reserve, independent of FSKit item lifetimes, removed at unmount.
- **Build the FSKit module in the macOS bundle.** Add the read-only module
  appex to the direct-download and App Store bundles, signed with the module
  entitlement, serving the core index and reads.
- **Mount from the application on macOS 26.** Run `/sbin/mount -F` into an
  application-owned folder, open the volume in Finder, track volumes, and
  unmount at quit and when the archive window closes.
- **Mount from the App Store editions on macOS 27.** Use
  `FSClient.mountSingleVolume` with the mount entitlement, and keep the command
  unavailable with a reason on macOS 26.
- **Guide the user to enable the module.** Detect a disabled module, explain
  the one-time switch in Login Items & Extensions, and open the pane with
  `openFileSystemExtensionsSettings()` on macOS 27.
- **Add "Open as Folder in Finder" commands.** A menu command and an optional
  double-click setting for archive types, with truthful capability state in
  each edition.
- **Handle busy volumes on eject.** Report which program holds the volume, and
  offer a forced unmount only after the user confirms it.
- **Detect archives changed while mounted.** Check the archive's identity,
  size and time on reads, fail with `EIO` after an in-place change, and offer
  to mount the new version.
- **Investigate Finder's repeated listing of big folders.** Reproduce with the
  probe on macOS 26.x and 27.x, compare with Apple's FSKit modules, and file
  a report with Apple.
- **Keep Spotlight and thumbnails from decoding solid archives.** Answer
  `.metadata_never_index` and, for solid archives, `.ql_disablethumbnails` at
  the volume root, and test the effect.
- **Match names regardless of Unicode normalization.** Look names up the way
  APFS does, so an NFD lookup finds an NFC name, and decide how case
  collisions appear.
- **Design password entry for encrypted archives.** Ask in the application
  before mounting and hand the key to the module over a private channel, never
  in mount options.
- **Test the volume in CI virtual machines.** Mount the fixtures from
  `make_fixtures.py` in a disposable macOS VM with a team-signed build, and
  compare them with their manifests.

## Reproduce

The prototype, the fixture generator and the measurement scripts are on the
`probe/finder-archive-mount` branch in `research/finder-archive-mount/fskit-probe/`,
with build and run instructions in its README. Run them only in a disposable
macOS 26.4 or later virtual machine: they relax AMFI, edit FSKit settings,
mount volumes and drive Finder.

The screenshots in `screenshots/` are native captures from that virtual
machine: macOS 26.6.2, a 1920 × 1080 display at 1× scale, light appearance,
default Finder settings. They are cropped to the window; the account name in
the Finder sidebar is painted over. Fixtures: `small.zip` and `big.zip` from
`make_fixtures.py --big`, `big.tar.gz` for the Open With capture, and a ZIP of
30,000 files in one folder for the loading capture.

## Sources

Opened on 2026-12-19. The Apple forum threads 860680 and 861231 returned a bot
check that day; their quotes come from search-engine excerpts.

Apple documentation:
[FSKit](https://developer.apple.com/documentation/fskit),
[FSPathURLResource](https://developer.apple.com/documentation/fskit/fspathurlresource),
[FSVolume.MountOptions](https://developer.apple.com/documentation/fskit/fsvolume/mountoptions),
[FSClient.mountSingleVolume](https://developer.apple.com/documentation/fskit/fsclient/mountsinglevolume(resource:bundleid:options:completionhandler:)),
[supported capabilities (macOS)](https://developer.apple.com/help/account/reference/supported-capabilities-macos),
[File Provider sample](https://developer.apple.com/documentation/fileprovider/synchronizing-files-using-file-provider-extensions),
[partial content fetching](https://developer.apple.com/documentation/fileprovider/nsfileproviderpartialcontentfetching),
[File Provider content](https://developer.apple.com/documentation/fileprovider/defining-your-file-provider-s-content),
[File Provider thumbnailing](https://developer.apple.com/documentation/fileprovider/nsfileproviderthumbnailing),
[File Provider item capabilities](https://developer.apple.com/documentation/fileprovider/nsfileprovideritemcapabilities),
[WWDC21 session 10182](https://developer.apple.com/videos/play/wwdc2021/10182/),
[Finder Sync](https://developer.apple.com/documentation/findersync),
[App Extension Programming Guide: Finder Sync](https://developer.apple.com/library/archive/documentation/General/Conceptual/ExtensibilityPG/Finder.html),
[App Review Guidelines](https://developer.apple.com/app-store/review/guidelines/),
[macOS 27 release notes](https://developer.apple.com/documentation/macos-release-notes/macos-27-release-notes).
Man pages `mount_nfs(8)`, `nfs(5)`, `mount_webdav(8)`, `hdiutil(1)` and the
NetFS header, read from the installed system.

Apple Developer Forums:
[799283](https://developer.apple.com/forums/thread/799283) (mounting from an application, performance),
[804432](https://developer.apple.com/forums/thread/804432) (module not found after re-registration),
[860680](https://developer.apple.com/forums/thread/860680) (FSKit entitlements and the App Store),
[861231](https://developer.apple.com/forums/thread/861231) (unmounting from a sandboxed application),
[861753](https://developer.apple.com/forums/thread/861753) (security-scoped path resources),
[702971](https://developer.apple.com/forums/thread/702971),
[720366](https://developer.apple.com/forums/thread/720366),
[721701](https://developer.apple.com/forums/thread/721701),
[737617](https://developer.apple.com/forums/thread/737617),
[742933](https://developer.apple.com/forums/thread/742933),
[773701](https://developer.apple.com/forums/thread/773701),
[805882](https://developer.apple.com/forums/thread/805882),
[812176](https://developer.apple.com/forums/thread/812176),
[812279](https://developer.apple.com/forums/thread/812279),
[817611](https://developer.apple.com/forums/thread/817611),
[843771](https://developer.apple.com/forums/thread/843771),
[858081](https://developer.apple.com/forums/thread/858081).

Projects and reports:
[apps-in-drive #36](https://github.com/grintzdel/apps-in-drive/issues/36),
[NTFSDriver #5](https://github.com/TeaganRicardo/NTFSDriver/issues/5),
[GHFS FSKit notes](https://github.com/indragiek/GHFS/blob/main/FSKIT.md),
[xntfs macOS 27 notes](https://github.com/HuanchuanTech/xntfs/blob/main/docs/macos27-support.md),
[fskit-nio-adapter 0.2.0](https://github.com/cryptomator/fskit-nio-adapter/releases/tag/0.2.0),
[sidemount: FSKit on macOS 26](https://sidemount.app/blog/fskit-macos-26),
[FSKit changes in the macOS 27 SDK](https://miniswift.run/whats-new/fskit/),
[S3Workbench #41](https://github.com/romainfrezier/S3Workbench/issues/41),
[oink #28](https://github.com/oinkvm/oink/issues/28),
[ZipMounter](https://apps.apple.com/us/app/zipmounter/id1315374401?mt=12),
[Mountain Duck](https://apps.apple.com/app/id1024974133),
[Cyberduck blog: integrated connect mode](https://blog.cyberduck.io/2025/08/12/integrated-connect-mode/),
[FUSE-T](https://github.com/macos-fuse-t/fuse-t),
[FUSE-T license](https://raw.githubusercontent.com/macos-fuse-t/fuse-t/main/License.txt),
[rclone nfsmount](https://rclone.org/commands/rclone_nfsmount/),
[sabre/dav: Finder](https://sabre.io/dav/clients/finder/),
[macFUSE releases](https://github.com/macfuse/macfuse/releases),
[macFUSE backends](https://github.com/macfuse/macfuse/wiki/FUSE-Backends),
[macFUSE getting started](https://github.com/macfuse/macfuse/wiki/Getting-Started),
[macFUSE license](https://github.com/macfuse/macfuse/blob/master/LICENSE.txt),
[macFUSE open source status](https://github.com/macfuse/macfuse/wiki/Open-Source-Status),
[ratarmount](https://github.com/mxmlnkn/ratarmount),
[Eclectic Light: Time Machine and iCloud Drive](https://eclecticlight.co/2024/07/05/how-time-machine-backs-up-icloud-drive-in-sonoma/).
