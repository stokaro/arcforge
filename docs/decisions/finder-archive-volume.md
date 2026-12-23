# What a mounted archive costs in Finder

**Decision, December 22, 2026.** Measured with prototypes. The volume for the
first point [exists](../architecture.md#read-only-archive-folders-on-macos),
and [a command opens it](../automation.md#read-an-archive-as-a-folder-on-macos)
([#906](https://github.com/stokaro/arcforge/issues/906)).

- The direct download and the free build show an archive as a **read-only disk
  image** on macOS 13 and later. ArcForge computes its blocks on request and
  serves them over HTTP on the loopback address
  ([#951](https://github.com/stokaro/arcforge/issues/951)). Finder shows
  100,000 files in one folder within 4 to 18 seconds. This needs no signature
  or entitlement from Apple.
- The App Store editions cannot attach such an image. They keep the FSKit
  module on macOS 27 ([#905](https://github.com/stokaro/arcforge/issues/905)),
  where the same folder takes three minutes. Before they mount an archive with
  more than 10,000 entries in one folder, they say how long Finder needs: about
  20 seconds for 30,000 files and three minutes for 100,000. They offer the
  ArcForge window as the first choice and **Open in Finder** as the second.
- Both offer **Eject** in ArcForge while Finder still loads, and force the
  unmount after the user confirms it
  ([#906](https://github.com/stokaro/arcforge/issues/906)). Closing the Finder
  window stops nothing.
- Both answer `.metadata_never_index` at the root of the volume.
- Do not count on `.ql_disablethumbnails`. Finder draws the previews anyway.
  Never decode a solid block again for the next read. Keep its decoded data,
  or access points for a compressed TAR, for as long as the volume is mounted.

This answers [#907](https://github.com/stokaro/arcforge/issues/907) and
[#950](https://github.com/stokaro/arcforge/issues/950). Apple has
[the report about FSKit volumes](../research/finder-fskit-report.md) since
December 22, 2026.

## Which volume

[The scripts](https://github.com/stokaro/arcforge/tree/2ed432c9c759aee5ec46ccd27b3fee5f86035293/research/finder-archive-mount/other-volumes)
timed each kind of volume with the same files and the same Finder script as
below. Seconds until the first rows, all runs:

| Volume | Files | macOS 26.6.2 | macOS 27.3 |
| --- | --- | --- | --- |
| **HFS+ image over HTTP** | 10,000 | 1.8, 12.5 | 1.7, 11.9 |
| | 30,000 | 4.2, 5.4 | 1.6, 1.6 |
| | 100,000 | 17.6, 10.8 | 9.3, 3.7 |
| SMB share | 10,000 | 0.9–14.0 | 0.9–12.5 |
| | 30,000 | 2.2–9.2 | 0.8 |
| | 100,000 | 7.3–37.5 | 2.3–2.7 |
| NFS export | 10,000 | 28 | not recognized |
| | 30,000 | 82 | 62 |
| | 100,000 | none after 400 | none after 400 |
| HFS+ image on the disk | 100,000 | 13.8–24.9 | 9.5–13.7 |
| APFS image on the disk | 100,000 | 4.0–4.8 | 7.1–8.4 |
| FSKit module | 100,000 | 180 | 172 |

The 12 seconds for 10,000 files came with the first folder after a volume was
attached again. Local images showed the same. Finder was idle 9 to 29 seconds
after it opened 100,000 files on the image over HTTP.

Finder was timed on macOS 26 and 27 only. HFS+, APFS and SMB report
`VOL_CAP_FMT_PATH_FROM_ID`. NFS does not, and its time grows like that of FSKit.

| | Image over HTTP | SMB share | NFS export | FSKit module |
| --- | --- | --- | --- | --- |
| Signature or entitlement | none | none | none | team signature and entitlement |
| Rights and prompts | ordinary user, no prompt | ordinary user, no prompt | administrator | the user turns the module on |
| App Sandbox | refused | `mount_smbfs` refused | refused ([study](../../research/finder-archive-mount/README.md#loopback-network-volume)) | macOS 27 |
| Oldest macOS | 13 | not tested below 26 | not tested below 26 | 26.4 |
| Unmount | `diskutil eject`, also from Finder | `umount` | failed as busy | `umount`, busy while Finder loads |
| What ArcForge has to write | an HFS+ catalog and a small HTTP server | an SMB 2/3 server with login and signing | an NFS server | the module |

NFS is out because of its times and rights. SMB is as fast as the image, but
its server is far more work, and all of that code parses input from other
programs.

### How macOS reads the image

`diskutil image attach --readOnly http://…` takes an address. Its help says
that it "Supports 'ram://&lt;size&gt;', file paths, http[s]".

- Attaching a 550 MB image took 19 requests and 80 KB. Finder's work on 140,000
  files read 53 MB, almost all of it the catalog. macOS 13 spells the option
  `-readOnly`. macOS 12 has no such command.
- `hdiutil attach` takes the same address and works on macOS 12 too, but it
  read the whole image first. Its reads then wait for each other: a small file
  took 17 seconds behind a slow one. With `diskutil`, a small file and a folder of
  30,000 files opened within half a second meanwhile.
- **Slow answers.** See [below](#slow-answers).
- **Errors.** Status 404 or 500, a closed connection and a short answer each
  failed the read at once, and the next file opened normally. A damaged file
  can fail this way.
- **Eject.** A program that waits for a read blocks `diskutil eject` and
  the forced unmount for up to 58 seconds. When the server ended, the read
  failed at once and the eject took 0.1 seconds. ArcForge must end its open
  requests first, and refuse new ones until the volume is gone. A program that
  copies a folder asks for the next file at once.
  macOS asks every program that watches volumes before it ejects one, and waits
  ten seconds for a program that does not answer. On macOS 26 and 27 that
  happened to the first eject within a minute after login, and not later. It
  does not depend on the image.

### Slow answers

macOS repeats a request without an answer after 30 seconds. After 60 seconds
the read fails. Nothing within an answer prolongs this: early headers, interim
answers (`100`, `102`, `103`), more header lines or chunk extensions. A closed
connection is tried three times at most. Status 503 fails at once.

A redirect (`302` or `307`) starts the 30 seconds again. macOS follows ten of
them, starts once more with the first address and follows ten again. The read
fails at the end of the 22nd request:

| Redirect after | Data after | macOS 13.7.4 | macOS 27.3 |
| --- | --- | --- | --- |
| 20 s | 100 s | read | read |
| 25 s | 400 s | read | read |
| 25 s | 3,000 s | failed after 550 s | failed after 550 s |
| 28 s | 700 s | failed after 616 s | failed after 616 s |

ArcForge redirects after 27 seconds, so a program waits up to ten minutes. The
decoder goes on after that and keeps its result for the next attempt.
Over SMB a read failed after 121 seconds.

### Who else can read it

- Every account on the Mac can see the address with `hdiutil info`, and every
  program can connect to the loopback address. A secret path alone protects
  nothing.
- One process reads the image: `/usr/libexec/diskimagesiod`, under the
  system account `_diskimagesiod`. An ordinary user can see the owner of a
  connection with `nettop`. `netstat -anv` shows it as well, but on macOS 27 it
  prints nothing when a program outside the system starts it. ArcForge accepts
  the first such process after it asked macOS to attach the image, and nobody
  else. A second image had a process of its own. A second account that attached
  the same address got the existing device. On macOS 13 the device files of the
  image are readable for everybody (mode 444), on later versions only for their
  owner. ArcForge sets mode 400 as soon as the image is attached. A program of
  another account that opens the device within that moment on macOS 13 can go on
  reading it.
- The volume ignores owners, so another account can read it below `/Volumes`,
  as with any disk image. A mount point in a folder with mode 700 prevented
  that.
- The server listens on `127.0.0.1` only. Nothing is visible on the network.

### App Sandbox

`diskutil` and `hdiutil` failed inside the sandbox, and so did a request to
open the address with DiskImageMounter. LaunchServices refuses that for
"sandboxed callers only". Outside the sandbox DiskImageMounter mounted the
image without a question. This is a rule of the system, so ArcForge does not
look for a way around it.

### ArcForge's own volume

ArcForge lays out the HFS+ volume itself from
[Apple's description](https://developer.apple.com/library/archive/technotes/tn/tn1150.html),
and [a check](../development.md#macos-archive-folders) reads it on macOS 13,
15, 26 and 27. `fsck_hfs` finds no fault. What it showed besides the
measurements above:

- macOS looks for other file systems when it attaches an image, up to offset
  2 MiB and in the last 526,848 bytes. A file there would have to be decoded,
  so the volume keeps both places free of files.
- One request asks for at most 1 MiB. The requests for a file that a program
  reads from start to end were up to 12 MiB apart, so a decoder needs a window
  that reaches as far.
- `diskutil image attach` cannot be stopped. When its process ends early, macOS
  attaches the image all the same, with or without a volume. ArcForge looks for
  its image in `hdiutil info` after a cancellation and detaches it.
- Every file needs its exact size first, which a plain `.gz` or `.xz` does not
  record.

## Large folders on FSKit volumes

Time until Finder shows the first rows in list view. "Probe" is the read-only
[FSKit module of the study](https://github.com/stokaro/arcforge/tree/c89994001686ec72d56953b0666706cfe9739900/research/finder-archive-mount/fskit-probe)
with a ZIP. It answers from memory. exFAT runs through Apple's own FSKit
module.

| Files in one folder | APFS, 26.6.2 / 27.3 | Probe, 26.6.2 / 27.3 | Apple's exFAT, 26.6.2 / 27.3 |
| --- | --- | --- | --- |
| 1,000 | not run | 1.1 s / 2.2 s | not run |
| 10,000 | 0.9 s / 1.2 s | 4.6 s / 4.1 s | 4.8 s / 8.1 s |
| 30,000 | not run | 17–23 s / 16 s | not run |
| 100,000 | 1.7 s / 6.8 s | 180 s / 172 s | more than 900 s on both |

What Finder asked for, with 100,000 files:

| | APFS | Probe | Reached the module |
| --- | --- | --- | --- |
| Entries from `getattrlistbulk` | 300,000 | 300,000 | 890,000–919,000 in about 3,000 requests |
| `getattrlist` calls | 705,000 | 503,000 | |
| `lstat` calls | none | 301,000 | 200,000 lookups, half of them for `._` names that do not exist |

- The module is not the cause. It used 0.6% of a processor while
  `coreservicesd` used 60% and Finder 44%. A request for 303 entries came
  every 15 ms at the start of the folder and every 130 ms at its end.
- CarbonCore keeps a tree of names in `coreservicesd` for volumes that cannot
  tell a path from a file number (`VOL_CAP_FMT_PATH_FROM_ID`). It finds a name
  by walking all known children of the folder, so the total grows with the
  square of their number. A profile of both systems showed this path.
- FSKit has no property for that capability. The time stayed the same with
  persistent object IDs off, with a case-insensitive volume and with all other
  features declared.
- A module cannot send smaller answers either. When it stops before the
  buffer is full, the system takes the folder for complete. `ls` then showed
  70 of 10,000 files, without an error.
- Without extended attributes Finder looks up twice as many `._` names.
  Limited extended attributes add one more request per file. Neither helps.

**Cancellation.** The window closed at once, 15 seconds after it was opened.
Finder still listed the folder more than five minutes later on both systems.
`umount` and `diskutil unmount` failed as busy. `diskutil unmount force`
worked immediately, and Finder and `coreservicesd` were idle within six
seconds.

## Spotlight and previews

30 pictures and 10 text files, 13.3 MB together, as a ZIP and as a TAR.GZ
that the module treats like one solid block. Both systems agree unless noted.

| Bytes that reached programs / bytes decoded | ZIP | Solid | TAR.GZ with access points |
| --- | --- | --- | --- |
| 30 s after mounting, and 30 s after Spotlight was asked to index | 0 | 0 | 0 |
| Finder shows the folder as icons | 13.3 MB | 13.3 MB / 635–837 MB | 13.3 MB / 79 and 195 MB |

- **Spotlight** read nothing by itself, with or without
  `.metadata_never_index`, and refused to index the volume when asked
  (`mdutil -i on`). The same files on an APFS disk image were indexed once
  asked, on a writable and on a read-only image. The control file prevented
  that. It costs one lookup and guards against a change of this default.
- **Previews.** Finder read every file completely, in 280 requests, as soon as
  it showed the icons. Each picture started the solid block again, so 13 MB
  of files cost up to 63 times as much decoding. The system looked up
  `.ql_disablethumbnails` and showed the previews all the same. The file has no
  effect on an APFS disk image either.
- **Opening on purpose** works in every case: a file read through the volume
  matched the original, Quick Look made its thumbnail and the Spotlight
  importer read the text. From the kernel's cache this cost nothing. On a
  fresh solid volume, 5,200 bytes of the last file cost 13.4 MB of decoding.
- Finder caches previews by file number and date. Two archives with equal
  numbers and dates shared them in an earlier run, so a module must give every
  archive its own volume identifier.

## Reproduce

Run this only in a disposable virtual machine
([macOS test VMs](../development.md#macos-test-vms)). The prototype needs relaxed
signature checks and drives Finder.

```sh
sh build.sh OUT
python3 -I finder_compare.py NAME /tmp/m/many OUT --archive big.zip --at /tmp/m
python3 -I finder_compare.py NAME /Volumes/CONTROL/many OUT
python3 -I finder_compare.py NAME /tmp/m/many OUT --archive big.zip --at /tmp/m --cancel 15
python3 -I quiet_volume.py OUT
```

The figures come from virtual machines with 6 processors and 12 GB of memory
on an Apple M5 Pro, two at a time. Each figure is one run, except for 30,000
files. Measure again when Apple answers the report or a new macOS version
changes FSKit.
