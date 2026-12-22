# How a file leaves an archive folder

**Decision, December 22, 2026.** Send a file to the program that reads it
while the decoder works, instead of unpacking it into a private copy first.
On Windows, no program sees a byte before the checksum of the whole file is
right. On Linux, a program that reads in order sees the data at once, and its
last read fails if the checksum is wrong. This answers
[#949](https://github.com/stokaro/arcforge/issues/949).

Before, every compressed file was decoded into a private copy, checked and
only then sent. The copies of one archive share 1 GiB, so a larger file did
not open at all, and Windows wrote the same data to the disk twice.

## Windows

A synthetic Cloud Files provider with full hydration sent files piece by
piece to another process. [Run 51107094335](https://github.com/stokaro/arcforge/actions/runs/51107094335)
did this on Windows 11 ARM64 and Windows Server 2025 x64 with
[these sources](https://github.com/stokaro/arcforge/blob/ef1a91c6db6cd56abfb7b36a99a1ee8184cdf6c7/research/partial-files/README.md).
Both systems behaved the same.

| Question | Answer |
| --- | --- |
| Does Windows split a 5 GiB file into several requests? | No. One request covers the whole file. |
| Can a program read the first bytes while the rest is on its way? | No. A read of the first 4 KiB returned after the last piece. |
| What stays when the reader gives up or the provider fails the last piece? | All pieces that were sent. The next request asks for the missing part only. |
| Can a program read those pieces after a failure? | No. It asks the provider for the missing part and fails with error 389 if that fails again. |
| What does `CF_OPERATION_TYPE_RESTART_HYDRATION` do in such a request? | Windows drops all pieces and asks for the whole file. The waiting read gets the new data. |

From this follow three rules:

- Keep the last piece, up to 1 MiB, until the decoder has compared the
  checksum. A wrong one fails the read, and no program saw the data.
- Start over when a request does not begin at 0. Pieces of an earlier attempt
  passed no check, and a decoder cannot continue in the middle anyway.
- Never write a second copy of the requested file. Small neighbors in the same
  solid block still get copies, at most 128 MiB together, because the next
  request usually asks for one of them.

## Linux

FUSE passes each read on to `afc`, so the data can go out while it is decoded.
The price is that the checksum comes last. Other tools make the same
choice: [GVfs](https://gitlab.gnome.org/GNOME/gvfs/-/blob/master/daemon/gvfsbackendarchive.c)
and the [KDE archive worker](https://invent.kde.org/network/kio-extras/-/blob/master/archive/kio_archivebase.cpp)
stream, and [mount-zip](https://github.com/google/mount-zip/blob/abc8095d8b78/lib/reader.cc)
keeps a buffer in memory until a program jumps.

- Files up to 8 MiB are decoded and checked before the first byte goes out. This
  costs a fraction of a second and covers most documents.
- A larger file streams as long as the program reads in order. The decoder stays
  at most 8 MiB ahead. The kernel sends some reads out of order, so the last
  1 MiB stays in memory.
- The read that reaches the end waits for the checksum and fails with `EIO` if it
  is wrong. `cp` then reports the error. A program that ignores read
  errors keeps damaged data, as it would with any disk.
- A jump ends the stream. Decoding again from the start for each jump would cost
  more than a private copy, so this open file uses a copy from then on.

One program reads a whole file with
[this script](../../research/folder-streaming/measure_linux.py), on an x86-64
Ubuntu laptop with an NVMe disk. "Before" is the build at `43a0d5242`, "after"
the one at `6e7bc59f1`. Each figure is one run.

| File | First bytes, before / after | Whole file, before / after | Written to the disk, before / after |
| --- | --- | --- | --- |
| ZIP, 1 MiB | 0.06 s / 0.06 s | 0.06 s / 0.06 s | 1 MiB / 1 MiB |
| ZIP, 1 GiB | 4.5 s / 0.001 s | 5.6 s / 4.3 s | 1 GiB / 0 |
| 7z, 1 GiB | 29.3 s / 0.004 s | 31.9 s / 28.2 s | 1 GiB / 0 |
| TAR.GZ, 1 GiB | 3.5 s / 0.001 s | 4.9 s / 3.6 s | 1 GiB / 0 |
| ZIP, 4 GiB | did not open / 0.001 s | did not open / 17.9 s | 0 |
| 7z, 4 GiB | did not open / 0.008 s | did not open / 110 s | 0 |
| TAR.GZ, 4 GiB | did not open / 0.002 s | did not open / 14.2 s | 0 |

`afc` used at most 31 MiB of memory, 5 to 8 MiB more than before. A program
that reads the first and then the last 4 KiB gets the end about as late as
before, after 4.3, 29.6 and 3.7 s for the 1 GiB files, and leaves a copy.

## Not chosen

- **Always make a copy, without a limit.** Simple, and every byte is checked
  first. It writes each file to the disk once more, needs as much free
  space, and the program waits for the last byte.
- **Entry points into the compressed stream**, as
  [ratarmount](https://github.com/mxmlnkn/ratarmount) keeps them. They make
  jumps cheap, but cost memory for each point and work for few methods. They
  can be added later for the formats that ArcForge already indexes.
- **Partial hydration on Windows** would let a program read the first bytes
  early. It would then also see data that fails the check later.
