# What a mounted archive costs in Finder

**Decision, December 22, 2026.** Measured with a prototype; ArcForge does not
mount archives in Finder yet
([#905](https://github.com/stokaro/arcforge/issues/905),
[#906](https://github.com/stokaro/arcforge/issues/906)). When it does:

- Before it mounts an archive with more than 10,000 entries in one folder,
  say how long Finder needs: about 20 seconds for 30,000 files and three
  minutes for 100,000. Offer the ArcForge window as the first choice and
  **Open in Finder** as the second.
- Offer **Eject** in ArcForge while Finder still loads, and force the unmount
  after the user confirms it. Closing the Finder window stops nothing.
- Answer `.metadata_never_index` at the root of the volume.
- Do not count on `.ql_disablethumbnails`. Finder draws the previews anyway.
  Never decode a solid block again for the next read. Keep its decoded data,
  or access points for a compressed TAR, for as long as the volume is mounted.

This answers [#907](https://github.com/stokaro/arcforge/issues/907).
[The report for Apple](../research/finder-fskit-report.md) is written but not
sent.

## Large folders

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
files. Measure again when Apple answers the report or a new macOS version changes FSKit.
