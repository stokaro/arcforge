# Decision: TAR provider

Status: accepted, 2026-12-04. Issue: #79. Contracts: [TAR archives](../tar.md).

## Context

ArcForge needs to read USTAR, PAX and GNU TAR, raw or inside one of the
compressed streams of #80, and to create and edit them without losing what
the archive holds. Opening a large `.tar.gz` is work the user started, so it
has no entry, metadata, read or time limit; it shows progress and stops when
canceled. Memory stays bounded all the same: a sparse map, a PAX record or a
long name cannot make the reader allocate without limit, and the member
index of a huge archive must not have to fit in memory.

The options were:

- **The `tar` crate (0.4.46).** It reads and writes the three variants and
  is already in the lockfile for `xtask`. It reads a PAX record or a GNU long
  name into memory as long as the header says, with no limit the caller can
  set. It reads only the old GNU sparse format, not PAX sparse 0.0, 0.1 or
  1.0, which GNU tar writes by default for sparse files. It gives no access
  to a member's raw header records, so a save cannot copy an untouched
  member byte for byte; its builder writes GNU long names for every long
  path whatever the archive used.
- **libarchive through FFI.** It reads and writes every variant, sparse
  files included, but it is C, it needs unsafe code that the workspace
  forbids outside the platform crates, and it is not on every target
  without a native dependency. It also decides on its own what to do with
  links and devices on extraction, which the shared placement policy must
  decide.
- **Async crates (`tokio-tar` and its forks).** They follow the `tar`
  crate's model and bring an async runtime the core does not use.
- **ArcForge's own reader and writer** in `crates/core/src/archive/tar`, on
  top of the stream decoders and encoders of #80.

## Decision

ArcForge reads and writes TAR itself, with no new dependency. The format is
small and fixed: 512-byte header records, PAX records, GNU long-name records
and the sparse maps. Owning the code lets each part follow ArcForge's
contracts instead of a library's defaults:

- **Bounded memory without capping the archive.** PAX records are read as
  they stream in: a member keeps the last value of each record ArcForge
  interprets, at most 16 MiB each like a GNU long name, and only the names
  and a digest of the others; global records are kept once for the archive.
  A sparse map of any length moves past 4096 segments to a file in the
  session's private folder. A header's checksum is checked before any field
  is used, and every offset and size is checked arithmetic on `u64`. Damage
  is reported with the member and offset where it was found, and the
  members before it stay readable.
- **One pass, no decoded copy.** A compressed TAR is listed by one forward
  pass of the stream decoder, keeping only the member index. Reading a member
  later decodes from the start of the stream up to it, in one pass for
  members asked for in archive order.
- **An index that does not have to fit in memory.** Up to 64 MiB of member
  records stay in memory. Past that, the records move to a file in a private
  folder of the process's session (#39), unlinked at once on Unix and
  deleted on close on Windows, and only the place of each record stays in
  memory. The file's volume keeps its free-space reserve.
- **Byte-for-byte saves.** A save copies each kept member's header records
  and data as they are read, checked against the listing, so unknown PAX
  records, xattrs, ACLs, owners, sparse maps and times stay exactly as
  written, and a header of any size is copied without holding it. Only a
  renamed member gets new name records, in the archive's own style, in the
  last extended header that GNU tar reads.
- **The shared policies.** Links, collisions, devices and FIFOs go through
  the same placement and link policy as ZIP and RAR; devices and FIFOs are
  never created.

The cost is code to maintain: the reader, the writer, the index and the
rewrite are about 7,900 lines, and their tests 3,400 more. The format is stable, and the tests
include archives written by GNU tar and bsdtar, so drift shows up as a test
failure rather than as a silent difference.

## Interoperability

Tests generate their fixtures at run time. The read tests build archives
record by record (USTAR, PAX with every sparse version, GNU long names and
old sparse maps, V7, damaged headers), and both GNU tar and bsdtar write
archives that ArcForge must list and extract to the same tree.

Three independent readers check what ArcForge writes: GNU tar, bsdtar and
Python's `tarfile`. These writer paths are covered, as a new archive and
as a rename saved into a copy: a USTAR name split into the prefix field, a
GNU long-name record, a PAX path record, raw, and gzip, XZ, bzip2 and
Zstandard written again. A TAR inside zlib, lzip or Brotli is read back by
ArcForge only, since neither tar reads those streams. Both tars list and extract each file to the same
tree, with modes and times, and Python reads every file's data. A save of
an archive with every promised record (a global header and a private
record nobody interprets, owner names and IDs, `SCHILY.xattr.*`,
`SCHILY.acl.*`, access and change times, PAX 0.1, PAX 1.0 and old GNU
sparse maps) is read back by Python, record for record, and extracted by
both tars; on Linux they run with `--xattrs --acls`, and the extracted
file must carry the extended attribute and the ACL entry. Archives that GNU tar and bsdtar
wrote, one with a private global record, keep it through a rename and a
deletion. A test whose reader is missing skips with a message on a
developer machine and fails in CI, where the native job installs the
readers. The runs recorded with the change used GNU tar 1.35, bsdtar 3.5.3
(libarchive 3.7.4) and Python 3.15 on macOS, and GNU tar 1.34, bsdtar 3.6.2
(libarchive 3.6.2) and Python 3.11 in a Debian bookworm container.

## Measurements

See [TAR archives](../tar.md#measurements) for the large-archive run: the
time, the bytes decoded, the peak memory and the temporary disk of listing a
large `.tar.gz` and extracting one member from it.

## Revisit when

- A TAR variant needs writing that the writer does not cover: sparse files,
  devices or links from disk (#79 creates files and folders only).
- Adding files to an existing TAR is planned: it needs the writer's member
  headers and the rewrite's copying together.
