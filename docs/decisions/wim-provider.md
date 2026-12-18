# Decision: WIM provider

Status: accepted, 2026-12-18. Issue: #87, part of #6. Contract:
[Windows images](../wim.md). Copied code:
[burnout-wim reuse](../burnout-wim-reuse.md).

## Context

Windows installs from WIM and ESD files, and administrators keep captured
images in them. ArcForge has to read them, make new ones and change files in
them on every system it runs on, without mounting an image and without
administrator rights. One file can hold several images that share data, so an
edit of one image must not touch another.

The options were:

- **wimlib.** The complete implementation, in C, under the LGPL 3 and the GPL.
  ArcForge's core and command line are MIT. Linking it or porting its source
  would put their license on the result. Its program `wimlib-imagex` makes and
  checks test files, as a separate process in a container.
- **The crates `wim`, `wim-format`, `ms-compress` and `newtua-mscompress`.**
  LGPL as well.
- **`wimkit` and `wim-parser`.** `wimkit` (Apache-2.0) has no file tree, no LZX
  and no LZMS. `wim-parser` reads less than that.
- **`burnout-wim` 3.4.1.** MIT, with decompressors for XPRESS, LZX and LZMS in
  safe Rust and no dependency. It reads whole resources into memory, has no
  split sets, no cancellation and no writer. Its repository moved to the GPL on
  2026-12-07, after this version was published.
- **DISM or the Windows imaging library.** On Windows only, and part of it
  needs administrator rights.

## Decision

ArcForge has its own WIM provider in `crates/core/src/archive/wim`, in Rust,
in the process, on every target. It takes the three decompressors of the
published `burnout-wim` 3.4.1 and writes everything around them anew: the
tables, split sets, bounds, the list, extraction, creation and saving.
There is no helper program and no new dependency.

### Reading

The reader takes WIM, split WIM and ESD files with stored, XPRESS, LZX and
LZMS data, alone or in solid resources. One image shows its files at the top.
Several images show a folder each, `Image 1 - Windows 11 Pro`, as the
partitions of a disk image do. An entry keeps the number of its image, so two
images with equal paths stay apart.

An encrypted ESD, as Windows Update downloads it, is named and refused: its
key is not in the file. A pipable WIM is a layout only wimlib reads, and is
refused with a hint to convert it.

### Writing

Creation writes one image. A save edits files inside the images of one file
that has stored, XPRESS or LZX data and no solid resource.

- **LZX and XPRESS have encoders of ArcForge's own.** They follow the
  published descriptions of the formats. `wimlib-imagex`, 7-Zip and DISM read
  what they write; see [evidence](#evidence).
- **LZMS, solid and split files are read only.** No LZMS encoder under a usable
  license exists. A solid resource would have to be compressed again as a
  whole for one changed file. Both need a writer of their own, and an ESD file
  is a delivery format that few people edit.
- **A save copies what it does not change.** Compressed data goes into the new
  file as it is stored. The metadata of the images the edit does not touch
  stays equal byte for byte. An edited image gets a new metadata resource, made
  from the bytes of the old entries, so fields ArcForge does not read stay too.
- **Data is dropped only with its last user.** The save counts the users in
  every image itself. DISM stores counts that are too low: in an image with two
  equal files it counts one. A save that trusted such a count would drop data a
  file still needs.
- **The images themselves are not edited.** Adding, removing and renaming
  images, and moving a file from one image to another, are left to a later
  change.

### Limits

Opening a file the user chose has no limit on entries, metadata, reads or
time. It reports progress and stops on Cancel. A script can set limits, and an
automatic preview has its own. These bounds hold in every case, so that a
damaged or hostile file cannot take more than it holds:

| What | Bound |
| --- | --- |
| Every offset and size | Checked against the length of the part before it is used |
| Blob table | Whole records of 50 bytes; the memory of its index counts as metadata |
| Metadata of an image | Counted against the metadata limit before it is read; compared with its SHA-1 |
| Folder depth | 1,024 levels |
| A list of files | Each entry is read once: a list that leads back to itself, or that another folder's list reaches, is refused |
| Path | 4,095 bytes |
| XML | 64 MiB, with 64 levels of elements |
| Reparse data | 16 KiB, the limit of Windows |
| Chunk size | What each codec allows: 4 to 64 KiB for XPRESS, 32 KiB to 2 MiB for LZX, 32 KiB to 1 GiB for LZMS |
| Memory to decode a chunk | The [decoder memory rule](decoder-memory.md), checked before anything is decoded |
| A resource that is not solid | Read a chunk at a time, never as a whole |
| Solid data | One decoded chunk is kept, 64 MiB in an ESD file |

Files in solid data are listed in the order of their data, so a test or an
extraction decodes each chunk once. An extraction that also restores the dates
of folders goes folder by folder, as for every format, and then decodes a
chunk again when it comes back to it.

## Evidence

**Reading.** The [fixtures](../../tests/fixtures/wim/README.md) come from
wimlib-imagex 1.14.4 and DISM 10.0.20348. The tests compare each file with the
hash its generator took before it made the image. Damaged and hostile files are
made in the tests.

**Writing.** Other programs read what ArcForge wrote on 2026-12-18:
wimlib-imagex 1.14.4 and 7-Zip 25.01 in a Debian 13 container, and DISM
10.0.20348.1 in a Windows Server Core ltsc2022 container. The
[scripts and commands](../../research/wim-fixtures/README.md) are in the
repository.

One image was made from a folder of 601 files and 83 folders, 34.5 MB of source
code, documentation, pictures, x86 programs and files whose sizes lie around
the chunk size:

| Compression | ArcForge | wimlib-imagex | `verify`, `apply` | 7-Zip `t`, `x` | DISM `/Apply-Image` |
| --- | --- | --- | --- | --- | --- |
| Stored | 34,613,491 bytes | 34,613,259 bytes (`none`) | Equal | Equal | Equal |
| XPRESS | 11,291,092 bytes | 11,268,119 bytes (`fast`) | Equal | Equal | Equal |
| LZX | 10,797,422 bytes | 10,445,684 bytes (`maximum`) | Equal | Equal | Equal |

"Equal" means the same files and folders with the same SHA-256; DISM also
restored every modification time.

Twelve fixtures were edited: a file renamed, a file deleted, a folder renamed,
a folder made and a folder of 14 files added to the first image. They have
stored data, XPRESS in chunks of 4, 32 and 64 KiB, LZX in chunks of 32 KiB,
64 KiB and 2 MiB, two images, the NTFS metadata, and no file at all; two come
from DISM. Each was applied before and after the edit.

- wimlib-imagex and 7-Zip verify all twelve. Contents are equal apart from the
  edit. Every entry that stayed, in the edited image and in the second image of
  the two files that have one, has the same attributes, times, security
  descriptor, streams and reparse data.
- DISM applies the eight files it was given whose chunk size it supports, with
  the same contents, attributes, creation and modification times, access rules,
  alternate data streams, hard links and link targets as before. It refuses
  XPRESS in chunks of 64 KiB and LZX in chunks of 64 KiB and 2 MiB, before the
  edit as well as after it.
- A hard-linked file with an alternate data stream was replaced in one fixture,
  and a hard-linked file with access rules and a file with a stream in another.
  All three readers see the new data and time, the kept stream and access
  rules, and the old data under the other name.

**Not changed on failure.** The tests stop a save by a write error, a full
disk, a cancellation and a change of the source, and compare the original byte
for byte.

